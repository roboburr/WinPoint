// WinPoint Acrylic Liquid Glass for Hyprland 0.57+.
//
// An exact port of the GNOME shell glass (extension/frostedBridge.js MODERN_LOOKUP_GLSL): liquid bevel refraction,
// 9-tap smoothing, 1.28 saturation, +0.025 rim light and 0.038 pixel grain over the blurred backdrop.
//
// No function hooks (Hyprland is built with LTO, its blur paths are inlined). Instead the plugin wraps the
// renderer's blur provider (CHyprGLRenderer::m_blur): every live blur goes through IGLBlurProvider::blurGL, a real
// virtual call that receives the surface's shape (box and radius) and owner. The wrapped Dual Kawase blur runs as
// before, then the WinPoint finish pass runs over its result for WinPoint's own surfaces only.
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

#include "titlebar.hpp"
#include "clones.hpp"
#include "snap.hpp"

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
uniform float u_alpha;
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
    if (u_mode == 1 && u_alpha <= 0.001) {
        fragColor = texture(u_raw, uv);
        return;
    }
    vec2 logical = size / s;
    vec2 bevelW = min(logical * 0.045, vec2(34.0)) * s;
    vec2 strength = min(logical * 0.02, vec2(15.0)) * s;
    rectUvMinMax(u_box, uv, uvMin, uvMax);
    vec4 g = glass(px, size, vec4(1.0), bevelW, strength, uv, uvMin, uvMax);
    fragColor = (u_mode == 1 && u_alpha < 0.999) ? mix(texture(u_raw, uv), g, u_alpha) : g;
}
)";

struct SProgram {
    GLuint program = 0, vao = 0;
    GLint  uTex = -1, uRaw = -1, uAlpha = -1, uSize = -1, uBox = -1, uScale = -1, uMode = -1, uCardCount = -1, uCards = -1;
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
        uAlpha     = glGetUniformLocation(prog, "u_alpha");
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

constexpr double kFocusFadeMs = 340.0;

struct SWindowFade {
    PHLWINDOWREF                          win;
    float                                 from      = 0.F;
    float                                 to        = 0.F;
    float                                 current   = 0.F;
    bool                                  active    = false;
    bool                                  animating = false;
    std::chrono::steady_clock::time_point start{};
};

std::unordered_map<uintptr_t, SWindowFade> g_windowFades;

bool isWinPointAppWindow(PHLWINDOW w) {
    if (!w)
        return false;
    const std::string_view cls = w->metadata().appID();
    return cls.starts_with("io.github.win11shell.") &&
           cls != "io.github.win11shell.Search" &&
           cls != "io.github.win11shell.Start" &&
           cls != "io.github.win11shell.Panel" &&
           cls != "io.github.win11shell.Flyout" &&
           cls != "io.github.win11shell.Desktop" &&
           !cls.starts_with("io.github.win11shell.SecondaryTaskbar") &&
           !cls.starts_with("io.github.win11shell.SecondaryDesktop");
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

float stepWindowFade(PHLWINDOW w) {
    if (!w)
        return 1.F;
    const auto now = std::chrono::steady_clock::now();
    const auto key = reinterpret_cast<uintptr_t>(w.get());
    const bool want = wantsWindowBlurActive(w);
    auto it = g_windowFades.find(key);
    if (it == g_windowFades.end()) {
        SWindowFade st;
        st.win       = w;
        st.from      = 0.F;
        st.current   = 0.F;
        st.to        = want ? 1.F : 0.F;
        st.active    = want;
        st.animating = want;
        st.start     = now;
        it = g_windowFades.emplace(key, st).first;
    } else if (it->second.active != want) {
        // Advance current position before reversing so mid-fade reversals stay continuous.
        if (it->second.animating) {
            const double elapsed = std::chrono::duration<double, std::milli>(now - it->second.start).count();
            const float p = std::clamp(static_cast<float>(elapsed / kFocusFadeMs), 0.F, 1.F);
            const float ease = 1.F - std::pow(1.F - p, 3.F);
            it->second.current = it->second.from + (it->second.to - it->second.from) * ease;
        }
        it->second.from      = it->second.current;
        it->second.to        = want ? 1.F : 0.F;
        it->second.active    = want;
        it->second.animating = std::fabs(it->second.to - it->second.current) > 0.001F;
        it->second.start     = now;
    }
    auto& st = it->second;
    if (st.animating) {
        const double elapsed = std::chrono::duration<double, std::milli>(now - st.start).count();
        const float p = std::clamp(static_cast<float>(elapsed / kFocusFadeMs), 0.F, 1.F);
        const float ease = 1.F - std::pow(1.F - p, 3.F);
        st.current = st.from + (st.to - st.from) * ease;
        if (p >= 1.F) {
            st.current   = st.to;
            st.animating = false;
        }
    }
    return st.current;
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
        m_inner->expandDamage(damage, multiplier);
        damage.expand(48.0 * multiplier);
    }

    SP<CGLFramebuffer> blurGL(CRenderContext& ctx, SP<CGLFramebuffer> source, float strength, const CRegion& damage, const SBlurContext& context) override {
        auto out = m_inner->blurGL(ctx, source, strength, damage, context);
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
        if (!out || fileExists("/tmp/winpoint-acrylic.off"))
            return out;

        float scale = 1.F;
        if (auto mon = ctx.m_data.pMonitor.lock(); mon && mon->m_scale > 0.05F)
            scale = mon->m_scale;

        const auto mode = classify(ctx, context, scale);
        if (mode == MODE_NONE || !g_prog.ensure())
            return out;

        auto dst    = dynamicPointerCast<CGLFramebuffer>(g_pHyprRenderer->getWorkBuffer(ctx));
        auto srcTex = out->getTexture();
        if (!dst || dst == out || dst == source || !srcTex || srcTex->m_texID == 0)
            return out;

        const auto box = context.shape->box;
        float alpha = 1.F;
        if (mode == MODE_WINDOW) {
            if (auto owner = context.owner.lock(); isWinPointAppWindow(owner)) {
                alpha = stepWindowFade(owner);
                // Continue the focus fade even when the pointer and window are stationary.
                // Damage issued in render.pre may already have been consumed by this frame.
                const auto key = reinterpret_cast<uintptr_t>(owner.get());
                if (g_windowFades.at(key).animating)
                    g_pHyprRenderer->scheduleFrameForAnimatedBlur(ctx, damage, false);
            }
        }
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
        glUniform1f(g_prog.uAlpha, alpha);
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
CHyprSignalListener    g_winActiveFadeListener;
CHyprSignalListener    g_winCloseFadeListener;
CHyprSignalListener    g_renderPreFadeListener;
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
    g_winActiveFadeListener = Event::bus()->m_events.window.active.listen([](PHLWINDOW, Desktop::eFocusReason) {
        for (const auto& w : Desktop::windowState()->windows()) {
            if (!isWinPointAppWindow(w))
                continue;
            const auto key = reinterpret_cast<uintptr_t>(w.get());
            auto it = g_windowFades.find(key);
            if (it == g_windowFades.end() || it->second.active != wantsWindowBlurActive(w)) {
                stepWindowFade(w);
                g_pHyprRenderer->damageWindow(w);
            }
        }
    });
    g_winCloseFadeListener = Event::bus()->m_events.window.close.listen([](PHLWINDOW w) {
        if (w)
            g_windowFades.erase(reinterpret_cast<uintptr_t>(w.get()));
    });
    g_renderPreFadeListener = Event::bus()->m_events.render.pre.listen([](PHLMONITOR mon) {
        if (!mon || g_windowFades.empty())
            return;
        const auto now = std::chrono::steady_clock::now();
        std::erase_if(g_windowFades, [](const auto& kv) { return kv.second.win.expired(); });
        for (auto& [_, st] : g_windowFades) {
            auto w = st.win.lock();
            if (!w || w->m_monitor.lock() != mon)
                continue;
            // A drag can start or end independently of a focus event.
            // Re-evaluate the target before deciding whether another frame is needed.
            if (st.active != wantsWindowBlurActive(w))
                stepWindowFade(w);
            if (!st.animating)
                continue;
            g_pHyprRenderer->damageWindow(w);
            const double elapsed = std::chrono::duration<double, std::milli>(now - st.start).count();
            if (elapsed >= kFocusFadeMs) {
                st.current   = st.to;
                st.animating = false;
            }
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

    return {"winpoint-acrylic", "WinPoint Acrylic Liquid Glass + Titlebars", "WinPoint", "0.9.48"};
}

APICALL EXPORT void PLUGIN_EXIT() {
    wp_snap::shutdown();
    wp_clones::shutdown();
    wp_titlebar::shutdown();
    g_layerOpenListener.reset();
    g_layerCloseListener.reset();
    g_winActiveFadeListener.reset();
    g_winCloseFadeListener.reset();
    g_renderPreFadeListener.reset();
    g_clickFocusListener.reset();
    if (g_draggedWindowCommand) {
        HyprlandAPI::unregisterHyprCtlCommand(g_handle, g_draggedWindowCommand);
        g_draggedWindowCommand.reset();
    }
    g_windowFades.clear();
    if (g_renderer && g_ours && g_renderer->m_blur.get() == g_ours) {
        auto inner = std::move(g_ours->m_inner);
        g_renderer->m_blur = std::move(inner);
    }
    g_ours = nullptr;
    g_prog.destroy();
}
