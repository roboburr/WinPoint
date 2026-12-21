// WinPoint Acrylic Liquid Glass for Hyprland 0.57+.
//
// An exact port of the GNOME shell glass (extension/frostedBridge.js MODERN_LOOKUP_GLSL): liquid bevel refraction,
// 9-tap smoothing, 1.28 saturation, +0.025 rim light and 0.038 pixel grain over the blurred backdrop.
//
// No function hooks (Hyprland is built with LTO, its blur paths are inlined). Instead the plugin wraps the
// renderer's blur provider (CHyprGLRenderer::m_blur): every live blur goes through IGLBlurProvider::blurGL, a real
// virtual call that receives the surface's shape (box and radius) and owner. The wrapped Dual Kawase blur runs as
// at a larger radius for app windows only. The WinPoint finish pass runs on our own surfaces.
#define WLR_USE_UNSTABLE

#include <GLES3/gl32.h>
#include <algorithm>
#include <any>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <format>
#include <functional>
#include <linux/input-event-codes.h>
#include <map>
#include <memory>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <sys/stat.h>
#include <unistd.h>
#include <unordered_map>
#include <unordered_set>
#include <variant>
#include <vector>
#include <hyprutils/math/Box.hpp>
#include <hyprutils/math/Region.hpp>
#include <hyprutils/memory/SharedPtr.hpp>
#include <hyprutils/memory/UniquePtr.hpp>
#include <hyprutils/memory/WeakPtr.hpp>

// The blur wrapper and the read-only, per-toplevel decoration queries need
// Hyprland internals. This plugin is built against the exact compositor ABI.
#define private public
#define protected public
#include <desktop/state/FadingOutState.hpp>
#include <desktop/state/FocusState.hpp>
#include <desktop/state/LayerFadeout.hpp>
#include <desktop/state/WindowState.hpp>
#include <layout/LayoutManager.hpp>
#include <layout/supplementary/DragController.hpp>
#include <protocols/ServerDecorationKDE.hpp>
#include <protocols/XDGDecoration.hpp>
#include <protocols/XDGShell.hpp>
#include <render/GLRenderer.hpp>
#include <render/OpenGL.hpp>
#include <render/Renderer.hpp>
#include <render/gl/GLFramebuffer.hpp>
#include <render/gl/blur/Provider.hpp>
#include <xwayland/XWayland.hpp>
#undef private
#undef protected

#include <desktop/view/LayerSurface.hpp>
#include <desktop/view/window/Window.hpp>
#include <desktop/view/window/WindowMetadata.hpp>
#include <event/EventBus.hpp>
#include <config/ConfigValue.hpp>
#include <input/Keys.hpp>
#include <managers/input/InputManager.hpp>
#include <output/Monitor.hpp>
#include <plugins/PluginAPI.hpp>
#include <plugins/PluginSystem.hpp>
#include <protocols/InputCapture.hpp>
#include <render/Context.hpp>
#include <state/MonitorState.hpp>

#include "titlebar.hpp"
#include "clones.hpp"
#include "snap.hpp"
#include "window-glass.hpp"

namespace {

using namespace Render;
using namespace Render::GL;

constexpr int kMaxCards = 16;

HANDLE g_handle = nullptr;

void logLine(const char* fmt, auto... args) {
    if (FILE* f = std::fopen("/tmp/winpoint-acrylic.log", "a")) {
        std::fprintf(f, fmt, args...);
        std::fputc('\n', f);
        std::fclose(f);
    }
}

enum SurfaceMode : int {
    MODE_NONE    = 0,
    MODE_WINDOW  = 1, // WinPoint apps and Start: all four edges, bevel 4.5 % <= 34 px, strength 2 % <= 15 px
    MODE_TASKBAR = 2, // secondary taskbar strip: top edge only, bevel 14 px, strength 5 px
    MODE_PANEL   = 3, // full-screen primary panel: taskbar band at bottom + flyout cards from flyout-rects.txt
};

constexpr const char* kVertSrc = R"(#version 300 es
precision highp float;
void main() {
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    gl_Position = vec4(pos, 0.0, 1.0);
}
)";

// extension/frostedBridge.js MODERN_LOOKUP_GLSL, in framebuffer pixels (logical px * scale).
constexpr const char* kFragSrc = R"(#version 300 es
precision highp float;
layout(location = 0) out vec4 fragColor;

uniform sampler2D u_tex;
uniform sampler2D u_raw;
uniform float u_gain;
uniform vec2  u_size;  // framebuffer size
uniform vec4  u_box;   // surface box in framebuffer pixels, top-left origin
uniform float u_scale;
uniform int   u_mode;
uniform int   u_card_count;
uniform vec4  u_cards[16]; // open flyout cards inside win11-panel (x, y, w, h in fb px)

vec4 glass(vec2 px, vec2 size, vec4 edges, vec2 bevelW, vec2 strength, vec2 uv, vec2 uvMin, vec2 uvMax) {
    float s = max(u_scale, 1.0);
    vec2 perPx = 1.0 / u_size;
    vec4 toEdge = vec4(px, size - px);
    vec4 bevel = edges * (1.0 - smoothstep(vec4(0.0), max(bevelW.xyxy, vec4(1.0)), toEdge));
    vec2 shift = vec2(bevel.x * bevel.x - bevel.z * bevel.z, bevel.y * bevel.y - bevel.w * bevel.w) * strength;
    vec2 baseUv = clamp(uv + shift * perPx, uvMin, uvMax);
    vec2 o1 = vec2( 5.5,  5.5) * s * perPx;
    vec2 o2 = vec2( 5.5, -5.5) * s * perPx;
    vec2 ox = vec2(12.5,  0.0) * s * perPx;
    vec2 oy = vec2( 0.0, 12.5) * s * perPx;
    vec4 sum = texture(u_tex, baseUv) * 0.24;
    sum += texture(u_tex, clamp(baseUv - o1, uvMin, uvMax)) * 0.11;
    sum += texture(u_tex, clamp(baseUv + o2, uvMin, uvMax)) * 0.11;
    sum += texture(u_tex, clamp(baseUv - o2, uvMin, uvMax)) * 0.11;
    sum += texture(u_tex, clamp(baseUv + o1, uvMin, uvMax)) * 0.11;
    sum += texture(u_tex, clamp(baseUv - ox, uvMin, uvMax)) * 0.08;
    sum += texture(u_tex, clamp(baseUv + ox, uvMin, uvMax)) * 0.08;
    sum += texture(u_tex, clamp(baseUv - oy, uvMin, uvMax)) * 0.08;
    sum += texture(u_tex, clamp(baseUv + oy, uvMin, uvMax)) * 0.08;
    float a = sum.a;
    vec3 rgb = (a > 0.001) ? (sum.rgb / a) : vec3(0.0);
    float rim = max(max(bevel.x, bevel.y), max(bevel.z, bevel.w));
    float luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    rgb = clamp(mix(vec3(luma), rgb, 1.28) + rim * 0.025, 0.0, 1.0);
    vec3 p3 = fract(vec3(floor(px).xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    float grain = fract((p3.x + p3.y) * p3.z) - 0.5;
    rgb = clamp(rgb + grain * 0.038, 0.0, 1.0);
    return vec4(rgb * a, a);
}

vec4 rectUvMinMax(vec4 r, vec2 uv, out vec2 uvMin, out vec2 uvMax) {
    vec2 halfTexel = 0.5 / u_size;
    uvMin = max(r.xy / u_size + halfTexel, vec2(0.0005));
    uvMax = min((r.xy + r.zw) / u_size - halfTexel, vec2(0.9995));
    uvMin = min(uvMin, uv);
    uvMax = max(uvMax, uv);
    return r;
}

void main() {
    vec2 frag = gl_FragCoord.xy;
    vec2 uv = frag / u_size;
    vec2 px = frag - u_box.xy;
    vec2 size = max(u_box.zw, vec2(1.0));
    if (px.x < 0.0 || px.y < 0.0 || px.x > size.x || px.y > size.y) {
        fragColor = texture(u_tex, uv);
        return;
    }

    vec2 uvMin, uvMax;
    float s = max(u_scale, 1.0);
    if (u_mode == 2) {
        rectUvMinMax(u_box, uv, uvMin, uvMax);
        fragColor = glass(px, size, vec4(0.0, 1.0, 0.0, 0.0), vec2(1.0, 14.0 * s), vec2(0.0, 5.0 * s), uv, uvMin, uvMax);
        return;
    }
    if (u_mode == 3) {
        float barH = 48.0 * s;
        float barTop = size.y - barH;
        if (px.y >= barTop) {
            rectUvMinMax(vec4(u_box.x, u_box.y + barTop, u_box.z, barH), uv, uvMin, uvMax);
            fragColor = glass(vec2(px.x, px.y - barTop), vec2(size.x, barH), vec4(0.0, 1.0, 0.0, 0.0),
                              vec2(1.0, 14.0 * s), vec2(0.0, 5.0 * s), uv, uvMin, uvMax);
            return;
        }
        for (int i = 0; i < 16; ++i) {
            if (i >= u_card_count) break;
            vec4 c = u_cards[i];
            if (frag.x >= c.x && frag.y >= c.y && frag.x <= c.x + c.z && frag.y <= c.y + c.w) {
                vec2 cSize = max(c.zw, vec2(1.0));
                vec2 cLog = cSize / s;
                vec2 bevelW = min(cLog * 0.045, vec2(34.0)) * s;
                vec2 strength = min(cLog * 0.02, vec2(15.0)) * s;
                rectUvMinMax(c, uv, uvMin, uvMax);
                fragColor = glass(frag - c.xy, cSize, vec4(1.0), bevelW, strength, uv, uvMin, uvMax);
                return;
            }
        }
        // Fallback for untracked panel regions (for example, right before rects arrive): finish without bevel.
        rectUvMinMax(u_box, uv, uvMin, uvMax);
        fragColor = glass(px, size, vec4(0.0), vec2(1.0), vec2(0.0), uv, uvMin, uvMax);
        return;
    }
    if (u_mode == 1 && u_gain <= 0.001) {
        fragColor = texture(u_raw, uv);
        return;
    }
    vec2 logical = size / s;
    vec2 bevelW = min(logical * 0.045, vec2(34.0)) * s;
    vec2 strength = min(logical * 0.02, vec2(15.0)) * s;
    rectUvMinMax(u_box, uv, uvMin, uvMax);
    vec4 g = glass(px, size, vec4(1.0), bevelW, strength, uv, uvMin, uvMax);
    fragColor = vec4(g.rgb * u_gain, g.a);
}
)";

struct SProgram {
    GLuint program = 0, vao = 0;
    GLint  uTex = -1, uRaw = -1, uGain = -1, uSize = -1, uBox = -1, uScale = -1, uMode = -1, uCardCount = -1, uCards = -1;
    bool   failed = false;

    static GLuint compile(GLenum type, const char* src) {
        GLuint sh = glCreateShader(type);
        glShaderSource(sh, 1, &src, nullptr);
        glCompileShader(sh);
        GLint ok = 0;
        glGetShaderiv(sh, GL_COMPILE_STATUS, &ok);
        if (!ok) {
            char log[2048] = {};
            glGetShaderInfoLog(sh, sizeof(log) - 1, nullptr, log);
            logLine("shader compile failed: %s", log);
            glDeleteShader(sh);
            return 0;
        }
        return sh;
    }

    bool ensure() {
        if (program)
            return true;
        if (failed)
            return false;
        GLuint vs = compile(GL_VERTEX_SHADER, kVertSrc), fs = compile(GL_FRAGMENT_SHADER, kFragSrc);
        if (!vs || !fs) {
            if (vs) glDeleteShader(vs);
            if (fs) glDeleteShader(fs);
            failed = true;
            return false;
        }
        GLuint prog = glCreateProgram();
        glAttachShader(prog, vs);
        glAttachShader(prog, fs);
        glLinkProgram(prog);
        glDeleteShader(vs);
        glDeleteShader(fs);
        GLint ok = 0;
        glGetProgramiv(prog, GL_LINK_STATUS, &ok);
        if (!ok) {
            char log[2048] = {};
            glGetProgramInfoLog(prog, sizeof(log) - 1, nullptr, log);
            logLine("program link failed: %s", log);
            glDeleteProgram(prog);
            failed = true;
            return false;
        }
        program    = prog;
        uTex       = glGetUniformLocation(prog, "u_tex");
        uRaw       = glGetUniformLocation(prog, "u_raw");
        uGain      = glGetUniformLocation(prog, "u_gain");
        uSize      = glGetUniformLocation(prog, "u_size");
        uBox       = glGetUniformLocation(prog, "u_box");
        uScale     = glGetUniformLocation(prog, "u_scale");
        uMode      = glGetUniformLocation(prog, "u_mode");
        uCardCount = glGetUniformLocation(prog, "u_card_count");
        uCards     = glGetUniformLocation(prog, "u_cards");
        glGenVertexArrays(1, &vao);
        return true;
    }

    void destroy() {
        if (vao)
            glDeleteVertexArrays(1, &vao);
        if (program)
            glDeleteProgram(program);
        vao = program = 0;
        failed = false;
    }
};

SProgram g_prog;

bool fileExists(const char* path) {
    return ::access(path, F_OK) == 0;
}

std::string flyoutRectsPath() {
    if (const char* xdg = std::getenv("XDG_RUNTIME_DIR"); xdg && *xdg)
        return std::string(xdg) + "/win11-gnome/flyout-rects.txt";
    return "/run/user/" + std::to_string(::geteuid()) + "/win11-gnome/flyout-rects.txt";
}

struct SFlyoutCache {
    std::string                path;
    struct timespec            mtime{};
    std::vector<std::array<float, 4>> logical;

    const std::vector<std::array<float, 4>>& load() {
        if (path.empty())
            path = flyoutRectsPath();
        struct stat st{};
        if (::stat(path.c_str(), &st) != 0) {
            logical.clear();
            mtime = {};
            return logical;
        }
        if (st.st_mtim.tv_sec == mtime.tv_sec && st.st_mtim.tv_nsec == mtime.tv_nsec)
            return logical;
        mtime = st.st_mtim;
        logical.clear();
        if (FILE* f = std::fopen(path.c_str(), "r")) {
            float x = 0, y = 0, w = 0, h = 0;
            while (logical.size() < kMaxCards && std::fscanf(f, "%f %f %f %f", &x, &y, &w, &h) == 4) {
                if (w > 1.0F && h > 1.0F)
                    logical.push_back({x, y, w, h});
            }
            std::fclose(f);
        }
        return logical;
    }
};

SurfaceMode classify(CRenderContext& ctx, const SBlurContext& context, float scale) {
    if (!context.shape)
        return MODE_NONE;
    const auto box = context.shape->box;
    if (auto owner = context.owner.lock()) {
        const std::string_view cls = owner->metadata().appID();
        if (cls == "io.github.win11shell.Search")
            return MODE_NONE;
        return cls.starts_with("io.github.win11shell.") ? MODE_WINDOW : MODE_NONE;
    }
    auto mon = ctx.m_data.pMonitor.lock();
    if (!mon)
        return MODE_NONE;
    const auto full = mon->m_transformedSize;
    if (box.w >= full.x - 2 && box.h >= full.y - 2)
        return MODE_PANEL;
    if (box.h <= 60.0 * scale && box.y + box.h >= full.y - 2)
        return MODE_TASKBAR;
    return MODE_WINDOW;
}

struct SWindowGlass {
    PHLWINDOWREF    win;
    wp_glass::Focus focus;
};

std::unordered_map<uintptr_t, SWindowGlass> g_windows;
wl_event_source* g_holdTimer = nullptr;

bool isWinPointAppWindow(PHLWINDOW w) {
    return w && wp_glass::appWindow(w->metadata().appID());
}

bool wantsWindowBlurActive(PHLWINDOW w) {
    if (!w)
        return false;
    if (Desktop::focusState()->isWindowActive(w))
        return true;
    // A window can briefly lose focus during an interactive move. A null drag target
    // must not match a window whose layout target has already been removed.
    const auto target = g_layoutManager->dragController()->target();
    return target && target == w->layoutTarget();
}

// Wake once at the earliest outstanding deadline. GTK drives the visible
// transition, so the compositor need not redraw a static blur every frame.
int expireHolds(void*) {
    using namespace std::chrono;
    const auto now = wp_glass::Clock::now();
    auto next = wp_glass::Clock::time_point::max();
    for (auto& [_, state] : g_windows) {
        auto& until = state.focus.until;
        if (until == wp_glass::Clock::time_point{})
            continue;
        if (until > now) {
            next = std::min(next, until);
            continue;
        }
        until = {};
        if (auto w = state.win.lock())
            g_pHyprRenderer->damageWindow(w);
    }
    if (next != wp_glass::Clock::time_point::max())
        wl_event_source_timer_update(g_holdTimer, ceil<milliseconds>(next - now).count());
    return 0;
}

void updateGlass(PHLWINDOW w, SWindowGlass& state) {
    if (state.focus.update(wantsWindowBlurActive(w), wp_glass::Clock::now())) {
        if (!state.focus.active)
            expireHolds(nullptr);
        g_pHyprRenderer->damageWindow(w);
    }
}

SWindowGlass& syncGlass(PHLWINDOW w) {
    auto& state = g_windows[reinterpret_cast<uintptr_t>(w.get())];
    if (state.win.expired())
        state = SWindowGlass{.win = w, .focus = {}};
    updateGlass(w, state);
    return state;
}

float windowGain(PHLWINDOW w) {
    auto& state = syncGlass(w);
    const auto now = wp_glass::Clock::now();
    // Native windows have no injected title bar to refresh the shared theme.
    static wp_glass::Clock::time_point nextCheck{};
    if (now >= nextCheck) {
        wp_titlebar::g_cfg.load();
        nextCheck = now + std::chrono::milliseconds(250);
    }
    return state.focus.gain(wp_titlebar::g_cfg.light, now);
}

class CWinPointBlurProvider final : public IGLBlurProvider {
  public:
    explicit CWinPointBlurProvider(UP<IGLBlurProvider>&& inner) : m_inner(std::move(inner)) {}

    eBlurType type() const noexcept override {
        return m_inner->type();
    }
    bool isAnimated(CRenderContext& ctx) const noexcept override {
        return m_inner->isAnimated(ctx);
    }
    // Live blur for every surface: only a live blur carries the surface's shape for the bevel.
    bool requiresLiveBlur() const noexcept override {
        return true;
    }
    void expandDamage(CRegion& damage, float multiplier = 1.F) const override {
        // Pass planning runs before a surface or monitor is selected.
        float scale = 1.F;
        for (const auto& monitor : State::monitorState()->monitors())
            scale = std::max(scale, static_cast<float>(monitor->m_scale));
        m_inner->expandDamage(damage, wp_glass::kStrength * multiplier);
        damage.expand(std::max(48, wp_glass::sampleMargin(scale)) * multiplier);
    }

    SP<CGLFramebuffer> blurGL(CRenderContext& ctx, SP<CGLFramebuffer> source, float strength, const CRegion& damage, const SBlurContext& context) override {
        float scale = 1.F;
        if (auto mon = ctx.m_data.pMonitor.lock(); mon && mon->m_scale > 0.05F)
            scale = mon->m_scale;
        const bool disabled = fileExists("/tmp/winpoint-acrylic.off");
        const auto owner = context.owner.lock();
        // An xdg popup has no blur owner, but its parent remains current.
        // Kit already clips its own backdrop to the menu contents. Blurring
        // the whole popup again would include the transparent shadow margin.
        if (!disabled && !owner && context.shape && !ctx.m_data.surface.expired()) {
            if (auto parent = ctx.m_data.currentWindow.lock(); parent && wp_glass::paintsPopupGlass(parent->metadata().appID()))
                return nullptr;
        }
        const auto mode = disabled ? MODE_NONE : classify(ctx, context, scale);
        const bool app = mode == MODE_WINDOW && isWinPointAppWindow(owner);
        // Kawase refreshes only the requested output region. Cover all
        // refracted taps to avoid reading stale texels on partial repaints.
        // Its own internal damage padding assumes unit strength.
        SP<CGLFramebuffer> out;
        if (mode != MODE_NONE) {
            CRegion expanded{damage};
            expanded.expand(wp_glass::sampleMargin(scale));
            if (app)
                m_inner->expandDamage(expanded, wp_glass::kStrength - 1.F);
            out = m_inner->blurGL(ctx, source, app ? strength * wp_glass::kStrength : strength, expanded, context);
        } else {
            out = m_inner->blurGL(ctx, source, strength, damage, context);
        }
        if (m_dropPending) {
            m_dropPending = false;
            float scale = 1.F;
            if (auto mon = ctx.m_data.pMonitor.lock(); mon && mon->m_scale > 0.05F)
                scale = mon->m_scale;
            for (auto& f : Desktop::fadingOutState()->fadeouts()) {
                auto lf = dynamicPointerCast<Desktop::CLayerFadeout>(f);
                if (!lf || !lf->m_realPosition) continue;
                if (std::fabs(lf->m_geometry.x - m_dropBox.x) < 2.0 && std::fabs(lf->m_geometry.y - m_dropBox.y) < 2.0 &&
                    std::fabs(lf->m_geometry.w - m_dropBox.w) < 2.0 && std::fabs(lf->m_geometry.h - m_dropBox.h) < 2.0) {
                    // Exact match to extension/frostedBridge.js: START_DROP = 12 logical px, 167 ms, ease-in cubic.
                    *lf->m_realPosition = Vector2D(m_dropBox.x, m_dropBox.y + 12.0);
                    (void)scale;
                    break;
                }
            }
        }
        if (!out || mode == MODE_NONE || !g_prog.ensure())
            return out;

        auto dst    = dynamicPointerCast<CGLFramebuffer>(g_pHyprRenderer->getWorkBuffer(ctx));
        auto srcTex = out->getTexture();
        if (!dst || dst == out || dst == source || !srcTex || srcTex->m_texID == 0)
            return out;

        const auto box = context.shape->box;
        const float gain = app ? windowGain(owner) : 1.F;
        auto rawTex = source ? source->getTexture() : nullptr;
        const GLuint rawTexId = (rawTex && rawTex->m_texID != 0) ? rawTex->m_texID : srcTex->m_texID;

        std::array<float, kMaxCards * 4> cards{};
        int cardCount = 0;
        if (mode == MODE_PANEL) {
            const auto& logical = m_flyouts.load();
            for (const auto& c : logical) {
                if (cardCount >= kMaxCards) break;
                cards[cardCount * 4 + 0] = static_cast<float>(box.x) + c[0] * scale;
                cards[cardCount * 4 + 1] = static_cast<float>(box.y) + c[1] * scale;
                cards[cardCount * 4 + 2] = c[2] * scale;
                cards[cardCount * 4 + 3] = c[3] * scale;
                ++cardCount;
            }
        }

        // Hyprland caches program, VAO, texture unit, blend and scissor state: restore every modified value.
        GLint prevProg = 0, prevVAO = 0, prevActive = 0, prevTex0 = 0, prevTex1 = 0, prevScissorBox[4] = {};
        glGetIntegerv(GL_CURRENT_PROGRAM, &prevProg);
        glGetIntegerv(GL_VERTEX_ARRAY_BINDING, &prevVAO);
        glGetIntegerv(GL_ACTIVE_TEXTURE, &prevActive);
        glActiveTexture(GL_TEXTURE1);
        glGetIntegerv(GL_TEXTURE_BINDING_2D, &prevTex1);
        glActiveTexture(GL_TEXTURE0);
        glGetIntegerv(GL_TEXTURE_BINDING_2D, &prevTex0);
        glGetIntegerv(GL_SCISSOR_BOX, prevScissorBox);
        const GLboolean prevBlend   = glIsEnabled(GL_BLEND);
        const GLboolean prevScissor = glIsEnabled(GL_SCISSOR_TEST);
        const GLboolean prevStencil = glIsEnabled(GL_STENCIL_TEST);

        dst->bind();
        glDisable(GL_BLEND);
        glDisable(GL_STENCIL_TEST);
        glDisable(GL_SCISSOR_TEST);

        glUseProgram(g_prog.program);
        glActiveTexture(GL_TEXTURE0);
        glBindTexture(GL_TEXTURE_2D, srcTex->m_texID);
        glUniform1i(g_prog.uTex, 0);
        glActiveTexture(GL_TEXTURE1);
        glBindTexture(GL_TEXTURE_2D, rawTexId);
        glUniform1i(g_prog.uRaw, 1);
        glUniform1f(g_prog.uGain, gain);
        glUniform2f(g_prog.uSize, static_cast<float>(out->m_size.x), static_cast<float>(out->m_size.y));
        glUniform4f(g_prog.uBox, static_cast<float>(box.x), static_cast<float>(box.y), static_cast<float>(box.w), static_cast<float>(box.h));
        glUniform1f(g_prog.uScale, scale);
        glUniform1i(g_prog.uMode, static_cast<int>(mode));
        glUniform1i(g_prog.uCardCount, cardCount);
        if (cardCount > 0)
            glUniform4fv(g_prog.uCards, cardCount, cards.data());
        glBindVertexArray(g_prog.vao);
        glDrawArrays(GL_TRIANGLES, 0, 3);

        glBindVertexArray(prevVAO);
        glUseProgram(prevProg);
        glActiveTexture(GL_TEXTURE1);
        glBindTexture(GL_TEXTURE_2D, prevTex1);
        glActiveTexture(GL_TEXTURE0);
        glBindTexture(GL_TEXTURE_2D, prevTex0);
        glActiveTexture(prevActive);
        glScissor(prevScissorBox[0], prevScissorBox[1], prevScissorBox[2], prevScissorBox[3]);
        if (prevBlend) glEnable(GL_BLEND);
        if (prevStencil) glEnable(GL_STENCIL_TEST);
        if (prevScissor) glEnable(GL_SCISSOR_TEST);

        dst->setImageDescription(out->imageDescription());
        return dst;
    }

    UP<IGLBlurProvider> m_inner;
    SFlyoutCache        m_flyouts;
    bool                m_dropPending = false;
    CBox                m_dropBox{};
};

CHyprGLRenderer*       g_renderer = nullptr;
CWinPointBlurProvider* g_ours     = nullptr;
CHyprSignalListener    g_layerOpenListener;
CHyprSignalListener    g_layerCloseListener;
CHyprSignalListener    g_winActiveGlassListener;
CHyprSignalListener    g_winCloseGlassListener;
CHyprSignalListener    g_renderPreGlassListener;
CHyprSignalListener    g_clickFocusListener;
SP<IPC::Socket1::SCommand> g_draggedWindowCommand;

} // namespace

APICALL EXPORT std::string PLUGIN_API_VERSION() {
    return HYPRLAND_API_VERSION;
}

APICALL EXPORT PLUGIN_DESCRIPTION_INFO PLUGIN_INIT(HANDLE handle) {
    g_handle = handle;

    const std::string hash = __hyprland_api_get_hash();
    if (hash != __hyprland_api_get_client_hash())
        throw std::runtime_error("winpoint-acrylic: built for a different Hyprland");

    for (auto* p : g_pPluginSystem->getAllPlugins()) {
        if (p && p->m_handle != handle && p->m_name == "winpoint-acrylic")
            throw std::runtime_error("winpoint-acrylic: already loaded");
    }

    g_renderer = dynamic_cast<CHyprGLRenderer*>(g_pHyprRenderer.get());
    if (!g_renderer || !g_renderer->m_blur)
        throw std::runtime_error("winpoint-acrylic: no OpenGL blur provider");

    g_holdTimer = wl_event_loop_add_timer(g_pCompositor->m_wlEventLoop, expireHolds, nullptr);
    if (!g_holdTimer)
        throw std::runtime_error("winpoint-acrylic: could not create window glass timer");

    auto wrapper = makeUnique<CWinPointBlurProvider>(std::move(g_renderer->m_blur));
    g_ours       = wrapper.get();
    g_renderer->m_blur = std::move(wrapper);

    // In click-to-focus mode the compositor's usual button handler can skip a
    // refocus when it still remembers a window that no longer has the keyboard.
    // On an ordinary click, use Hyprland's hit test and focus path directly.
    // This covers the window content and decorations without selecting on hover.
    g_clickFocusListener = Event::bus()->m_events.input.mouse.button.listen([](IPointer::SButtonEvent e, Event::SCallbackInfo& info) {
        if (info.cancelled || e.state != WL_POINTER_BUTTON_STATE_PRESSED ||
            (e.button != BTN_LEFT && e.button != BTN_RIGHT))
            return;
        // Let the compositor consume the first focus click if that option is enabled.
        static const auto swallowFocusClick = CConfigValue<Config::BOOL>("input:swallow_focus_click");
        if (*swallowFocusClick)
            return;
        if (g_pInputManager->getClickMode() != CLICKMODE_DEFAULT ||
            g_pSessionLockManager->isSessionLocked() || PROTO::inputCapture->isCaptured() ||
            g_pInputManager->isConstrained() ||
            g_pInputManager->hasHeldButtons() || g_pSeatManager->m_seatGrab ||
            g_layoutManager->dragController()->target())
            return;
        if (g_pInputManager->getModsFromAllKBs() & Input::HL_MODIFIER_META)
            return;
        g_pInputManager->refocus();
    });

    // Exact Ubuntu/GNOME Start entrance/exit (extension/frostedBridge.js: 12 px rise at opacity 1.0 in 220 ms,
    // 12 px drop + fade in 167 ms) so the whole rounded card and glass move together without clipping.
    g_layerOpenListener = Event::bus()->m_events.layer.opened.listen([](PHLLS layer) {
        if (!layer || layer->m_namespace != "win11-start")
            return;
        const auto goalPos  = layer->m_geometry.pos();
        const auto goalSize = layer->m_geometry.size();
        layer->positionAnimation()->setValueAndWarp(Vector2D(goalPos.x, goalPos.y + 12.0));
        layer->sizeAnimation()->setValueAndWarp(goalSize);
        if (auto& a = layer->alpha()[Desktop::View::LS_ALPHA_FADE])
            a->setValueAndWarp(1.F);
        layer->move(goalPos);
        layer->resize(goalSize);
    });
    g_layerCloseListener = Event::bus()->m_events.layer.closed.listen([](PHLLS layer) {
        if (!layer || layer->m_namespace != "win11-start" || !g_ours)
            return;
        g_ours->m_dropBox     = layer->m_geometry;
        g_ours->m_dropPending = true;
    });
    g_winActiveGlassListener = Event::bus()->m_events.window.active.listen([](PHLWINDOW, Desktop::eFocusReason) {
        for (const auto& w : Desktop::windowState()->windows()) {
            if (!isWinPointAppWindow(w))
                continue;
            syncGlass(w);
        }
    });
    g_winCloseGlassListener = Event::bus()->m_events.window.close.listen([](PHLWINDOW w) {
        if (w)
            g_windows.erase(reinterpret_cast<uintptr_t>(w.get()));
    });
    g_renderPreGlassListener = Event::bus()->m_events.render.pre.listen([](PHLMONITOR mon) {
        if (!mon || g_windows.empty())
            return;
        std::erase_if(g_windows, [](const auto& kv) { return kv.second.win.expired(); });
        // A drag can start or end independently of a focus event.
        for (auto& [_, st] : g_windows) {
            if (auto w = st.win.lock(); w && w->m_monitor.lock() == mon)
                updateGlass(w, st);
        }
    });

    // Let the GTK bridge retain the dragged window's translucent background
    // even if focus is temporarily transferred to another client.
    g_draggedWindowCommand = HyprlandAPI::registerHyprCtlCommand(handle, {
        .name = "winpoint-draggedwindow",
        .handler = [](const IPC::Socket1::SRequest&) -> IPC::Socket1::SResponse {
            const auto target = g_layoutManager->dragController()->target();
            if (target) {
                for (const auto& w : Desktop::windowState()->windows()) {
                    if (isWinPointAppWindow(w) && w->layoutTarget() == target)
                        return std::format("{{\"address\":\"0x{:x}\"}}", reinterpret_cast<uintptr_t>(w.get()));
                }
            }
            return "null";
        }
    });
    wp_snap::init();
    wp_titlebar::init(handle);
    wp_clones::init();

    return {"winpoint-acrylic", "WinPoint Acrylic Liquid Glass + Titlebars", "WinPoint", "0.9.49"};
}

APICALL EXPORT void PLUGIN_EXIT() {
    wp_snap::shutdown();
    wp_clones::shutdown();
    wp_titlebar::shutdown();
    g_layerOpenListener.reset();
    g_layerCloseListener.reset();
    g_winActiveGlassListener.reset();
    g_winCloseGlassListener.reset();
    g_renderPreGlassListener.reset();
    g_clickFocusListener.reset();
    if (g_draggedWindowCommand) {
        HyprlandAPI::unregisterHyprCtlCommand(g_handle, g_draggedWindowCommand);
        g_draggedWindowCommand.reset();
    }
    if (g_holdTimer)
        wl_event_source_remove(g_holdTimer);
    g_holdTimer = nullptr;
    g_windows.clear();
    if (g_renderer && g_ours && g_renderer->m_blur.get() == g_ours) {
        auto inner = std::move(g_ours->m_inner);
        g_renderer->m_blur = std::move(inner);
    }
    g_ours = nullptr;
    g_prog.destroy();
}
