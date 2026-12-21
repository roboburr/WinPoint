// WinPoint per-app titlebar decoration for Hyprland 0.57+ (mirrors extension/titlebarBridge.js).
// Reads per-app title bar preferences and theme.mode from ~/.config/win11-gnome/settings.json.
// Draws the 32 px WinPoint bar natively as a sticky top window decoration so dragging, resizing, snapping,
// maximizing, stacking and animations stay locked to the window with zero frame drift.
#pragma once

#include <cairo/cairo.h>
#include <glib.h>
#include <pango/pangocairo.h>

#include <algorithm>
#include <charconv>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <format>
#include <string>
#include <string_view>
#include <sys/stat.h>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#include <desktop/state/FocusState.hpp>
#include <desktop/state/WindowState.hpp>
#include <desktop/view/window/Window.hpp>
#include <desktop/view/window/WindowMetadata.hpp>
#include <desktop/view/window/WindowPresentation.hpp>
#include <workspace/HLWorkspace.hpp>
#include <event/EventBus.hpp>
#include <layout/LayoutManager.hpp>
#include <layout/supplementary/DragController.hpp>
#include <managers/fullscreen/FullscreenController.hpp>
#include <output/Monitor.hpp>
#include <plugins/PluginAPI.hpp>
#include <render/Context.hpp>
#include <render/Renderer.hpp>
#include <render/Texture.hpp>
#include <render/decorations/DecorationPositioner.hpp>
#include <render/decorations/IHyprWindowDecoration.hpp>
#include <render/pass/TexPassElement.hpp>

#include "titlebar-decorations.hpp"
#include "bounds.hpp"

namespace wp_titlebar {

constexpr double kBarHeight  = 32.0;
constexpr double kBtnWidth   = 46.0;
constexpr double kBtnGroupW  = kBtnWidth * 3.0;
constexpr uint32_t kBtnLeft  = 272;

// Tiny JSON string helpers for settings.json (no extra library dependency).
inline void skipWs(const std::string& s, size_t& i) {
    while (i < s.size() && (s[i] == ' ' || s[i] == '\t' || s[i] == '\n' || s[i] == '\r'))
        ++i;
}

inline bool parseJsonString(const std::string& s, size_t& i, std::string& out) {
    skipWs(s, i);
    if (i >= s.size() || s[i] != '"')
        return false;
    ++i;
    out.clear();
    while (i < s.size()) {
        char c = s[i++];
        if (c == '"')
            return true;
        if (c == '\\' && i < s.size()) {
            char e = s[i++];
            if (e == '"' || e == '\\' || e == '/') out.push_back(e);
            else if (e == 'n') out.push_back('\n');
            else if (e == 't') out.push_back('\t');
            else if (e == 'r') out.push_back('\r');
            else out.push_back(e);
        } else {
            out.push_back(c);
        }
    }
    return false;
}

inline void skipJsonValue(const std::string& s, size_t& i) {
    skipWs(s, i);
    if (i >= s.size()) return;
    if (s[i] == '"') {
        std::string tmp;
        parseJsonString(s, i, tmp);
    } else if (s[i] == '{' || s[i] == '[') {
        char open = s[i++], close = (open == '{') ? '}' : ']';
        int depth = 1;
        while (i < s.size() && depth > 0) {
            if (s[i] == '"') {
                std::string tmp;
                parseJsonString(s, i, tmp);
            } else if (s[i] == open) {
                ++depth;
                ++i;
            } else if (s[i] == close) {
                --depth;
                ++i;
            } else {
                ++i;
            }
        }
    } else {
        while (i < s.size() && s[i] != ',' && s[i] != '}' && s[i] != ']' && s[i] != ' ' && s[i] != '\n' && s[i] != '\r' && s[i] != '\t')
            ++i;
    }
}

inline void parseOverrides(const std::string& content, size_t& i, Overrides& overrides) {
    ++i;
    while (i < content.size()) {
        skipWs(content, i);
        if (i >= content.size() || content[i] == '}') { ++i; break; }
        if (content[i] == ',') { ++i; continue; }
        std::string id, mode;
        if (!parseJsonString(content, i, id)) break;
        skipWs(content, i);
        if (i >= content.size() || content[i++] != ':') break;
        if (!parseJsonString(content, i, mode)) {
            skipJsonValue(content, i);
            continue;
        }
        id = stripDesktop(toLower(id));
        if (id.empty()) continue;
        if (mode == "auto") overrides[id] = BarMode::Auto;
        else if (mode == "always") overrides[id] = BarMode::Always;
        else if (mode == "never") overrides[id] = BarMode::Never;
    }
}

struct SConfig : TitlebarPolicy {
    static constexpr uint32_t       defaultAccent = 0x0078d4;
    std::string                     path;
    struct timespec                 mtime{};
    uint64_t                        generation = 0;
    bool                            light = false;
    uint32_t                        accent = defaultAccent;

    const SConfig& load() {
        if (path.empty()) {
            const char* home = std::getenv("HOME");
            path = (home && *home) ? (std::string(home) + "/.config/win11-gnome/settings.json") : "";
        }
        if (path.empty())
            return *this;
        struct stat st{};
        if (::stat(path.c_str(), &st) != 0) {
            if (!wanted.empty() || !hidden.empty() || !overrides.empty() || light || accent != defaultAccent) {
                wanted.clear();
                hidden.clear();
                overrides.clear();
                aliases.clear();
                light = false;
                accent = defaultAccent;
                ++generation;
            }
            mtime = {};
            return *this;
        }
        if (st.st_mtim.tv_sec == mtime.tv_sec && st.st_mtim.tv_nsec == mtime.tv_nsec)
            return *this;
        mtime = st.st_mtim;

        std::string content;
        if (FILE* f = std::fopen(path.c_str(), "r")) {
            char buf[4096];
            while (size_t n = std::fread(buf, 1, sizeof(buf), f))
                content.append(buf, n);
            std::fclose(f);
        }

        std::unordered_set<std::string> nextWanted;
        std::unordered_set<std::string> nextHidden;
        Overrides nextOverrides;
        bool nextLight = false;
        uint32_t nextAccent = defaultAccent;

        size_t i = 0;
        skipWs(content, i);
        if (i < content.size() && content[i] == '{') {
            ++i;
            while (i < content.size()) {
                skipWs(content, i);
                if (i >= content.size() || content[i] == '}') break;
                if (content[i] == ',') { ++i; continue; }
                std::string key;
                if (!parseJsonString(content, i, key)) break;
                skipWs(content, i);
                if (i < content.size() && content[i] == ':') ++i;
                skipWs(content, i);
                if (key == "windows" && i < content.size() && content[i] == '{') {
                    ++i;
                    while (i < content.size()) {
                        skipWs(content, i);
                        if (i >= content.size() || content[i] == '}') { ++i; break; }
                        if (content[i] == ',') { ++i; continue; }
                        std::string wk;
                        if (!parseJsonString(content, i, wk)) break;
                        skipWs(content, i);
                        if (i < content.size() && content[i] == ':') ++i;
                        skipWs(content, i);
                        if (wk == "titlebarOverrides" && i < content.size() && content[i] == '{') {
                            parseOverrides(content, i, nextOverrides);
                        } else if ((wk == "forceTitlebar" || wk == "hideTitlebarHyprland") &&
                            i < content.size() && content[i] == '[') {
                            auto& entries = wk == "forceTitlebar" ? nextWanted : nextHidden;
                            ++i;
                            while (i < content.size()) {
                                skipWs(content, i);
                                if (i >= content.size() || content[i] == ']') { ++i; break; }
                                if (content[i] == ',') { ++i; continue; }
                                std::string item;
                                if (parseJsonString(content, i, item)) {
                                    auto id = stripDesktop(toLower(item));
                                    if (!id.empty()) entries.insert(std::move(id));
                                } else {
                                    skipJsonValue(content, i);
                                }
                            }
                        } else {
                            skipJsonValue(content, i);
                        }
                    }
                } else if (key == "theme" && i < content.size() && content[i] == '{') {
                    ++i;
                    while (i < content.size()) {
                        skipWs(content, i);
                        if (i >= content.size() || content[i] == '}') { ++i; break; }
                        if (content[i] == ',') { ++i; continue; }
                        std::string tk;
                        if (!parseJsonString(content, i, tk)) break;
                        skipWs(content, i);
                        if (i < content.size() && content[i] == ':') ++i;
                        skipWs(content, i);
                        if (tk == "accent") {
                            std::string hex;
                            if (!parseJsonString(content, i, hex))
                                skipJsonValue(content, i);
                            else if (hex.size() == 7 && hex.front() == '#') {
                                uint32_t rgb = 0;
                                const auto end = hex.data() + hex.size();
                                const auto result = std::from_chars(hex.data() + 1, end, rgb, 16);
                                if (result.ec == std::errc{} && result.ptr == end)
                                    nextAccent = rgb;
                            }
                        } else if (tk == "mode") {
                            std::string val;
                            if (parseJsonString(content, i, val))
                                nextLight = (toLower(val) == "light");
                            else
                                skipJsonValue(content, i);
                        } else {
                            skipJsonValue(content, i);
                        }
                    }
                } else {
                    skipJsonValue(content, i);
                }
            }
        }

        if (wanted != nextWanted || hidden != nextHidden || overrides != nextOverrides) {
            wanted = std::move(nextWanted);
            hidden = std::move(nextHidden);
            overrides = std::move(nextOverrides);
            loadAliases();
        }
        light  = nextLight;
        accent = nextAccent;
        ++generation;
        return *this;
    }

    // Resolve only configured desktop entries, on preference changes. Never
    // guess from a substring of the executable or the window's title.
    void loadAliases() {
        aliases.clear();
        if (overrides.empty() && wanted.empty() && hidden.empty()) return;
        std::unordered_set<std::string> seen;
        const auto scan = [&](const char* base) {
            const std::string dir = std::string(base) + "/applications";
            GDir* d = g_dir_open(dir.c_str(), 0, nullptr);
            if (!d) return;
            while (const char* name = g_dir_read_name(d)) {
                if (!std::string_view(name).ends_with(".desktop")) continue;
                const auto id = stripDesktop(toLower(name));
                if ((!overrides.contains(id) && !wanted.contains(id) && !hidden.contains(id)) || !seen.insert(id).second)
                    continue;
                const auto path = dir + "/" + name;
                struct stat st{};
                if (::stat(path.c_str(), &st) || !S_ISREG(st.st_mode) || st.st_size > 1024 * 1024)
                    continue;
                auto* file = g_key_file_new();
                if (g_key_file_load_from_file(file, path.c_str(), G_KEY_FILE_NONE, nullptr) &&
                    !g_key_file_get_boolean(file, "Desktop Entry", "Hidden", nullptr)) {
                    if (auto* wm = g_key_file_get_string(file, "Desktop Entry", "StartupWMClass", nullptr)) {
                        const auto cls = stripDesktop(toLower(wm));
                        if (!cls.empty()) {
                            // Multiple configured launchers can share a class.
                            // An ambiguous alias must not affect all their windows.
                            auto [it, added] = aliases.emplace(cls, id);
                            if (!added && it->second != id) it->second.clear();
                        }
                        g_free(wm);
                    }
                }
                g_key_file_free(file);
            }
            g_dir_close(d);
        };
        scan(g_get_user_data_dir());
        for (auto dirs = g_get_system_data_dirs(); *dirs; ++dirs)
            scan(*dirs);
    }

    bool eligible(PHLWINDOW w) const {
        if (!w || w->backend().traits().overrideRedirect)
            return false;
        const auto cls = toLower(w->metadata().appID());
        const auto init = toLower(w->metadata().initialAppID());
        // WinPoint's own apps already contain their title bar and caption buttons.
        return !cls.starts_with("io.github.win11shell.") &&
               !init.starts_with("io.github.win11shell.");
    }

    bool matches(PHLWINDOW w) const {
        if (!eligible(w))
            return false;
        const auto cls = stripDesktop(toLower(w->metadata().appID()));
        const auto init = stripDesktop(toLower(w->metadata().initialAppID()));
        const auto mode = preference(cls, init);
        if (mode != BarMode::Auto)
            return mode == BarMode::Always;
        const auto traits = w->backend().traits();
        if ((cls.empty() && init.empty()) || !traits.wantsFocus || traits.preventsFocus ||
            traits.transient || traits.modal || traits.suggestsNoBorder || knownClientBar(cls) || knownClientBar(init))
            return false;
        if (omarchyOverlay(w))
            return false;
        if (needsCompositorButtons(cls) || needsCompositorButtons(init))
            return true;
        return w->backend().isX11() ? g_x11.serverBar(w) : waylandServerBar(w->backend().surface());
    }
};

inline SConfig g_cfg;
inline HANDLE  g_handle = nullptr;

inline bool disabled() {
    return ::access("/tmp/winpoint-titlebar.off", F_OK) == 0;
}

class CWinPointTitlebar final : public IHyprWindowDecoration {
  public:
    explicit CWinPointTitlebar(PHLWINDOW w) : IHyprWindowDecoration(w), m_win(w) {}

    eDecorationType getDecorationType() override {
        return DECORATION_CUSTOM;
    }

    eDecorationLayer getDecorationLayer() override {
        return DECORATION_LAYER_OVER;
    }

    uint64_t getDecorationFlags() override {
        return DECORATION_ALLOWS_MOUSE_INPUT | DECORATION_PART_OF_MAIN_WINDOW;
    }

    std::string getDisplayName() override {
        return "WinPointTitlebar";
    }

    bool visible() const {
        if (disabled())
            return false;
        auto w = m_win.lock();
        if (!w)
            return false;
        if (!g_cfg.matches(w))
            return false;
        const auto modes = Fullscreen::controller()->getFullscreenModes(w);
        return modes.internal != Fullscreen::FSMODE_FULLSCREEN;
    }

    SDecorationPositioningInfo getPositioningInfo() override {
        SDecorationPositioningInfo info;
        info.policy   = DECORATION_POSITION_STICKY;
        info.edges    = DECORATION_EDGE_TOP;
        info.priority = 50;
        info.reserved = true;
        info.desiredExtents = visible() ? SBoxExtents{{0.0, kBarHeight}, {0.0, 0.0}} : SBoxExtents{{0.0, 0.0}, {0.0, 0.0}};
        return info;
    }

    void onPositioningReply(const SDecorationPositioningReply& reply) override {
        m_assignedBox = reply.assignedGeometry;
    }

    CBox assignedBoxGlobal(const Render::SWindowRenderPresentation& presentation) const {
        CBox box = m_assignedBox;
        box.translate(g_pDecorationPositioner->getEdgeDefinedPoint(DECORATION_EDGE_TOP, m_win));
        box.translate(presentation.workspaceOffset);
        return box;
    }

    CBox assignedBoxGlobal() const {
        auto w = m_win.lock();
        if (!w) return {};
        return assignedBoxGlobal(w->presentation().renderPresentation());
    }

    void damageEntire() override {
        auto w = m_win.lock();
        if (!w) return;
        auto box = assignedBoxGlobal();
        box.translate(w->presentation().floatingOffset());
        g_pHyprRenderer->damageBox(box);
    }

    void updateWindow(PHLWINDOW) override {
        damageEntire();
    }

    void onWindowFocus() override {
        damageEntire();
    }

    int hitButton(double relX, double barW) const {
        if (barW < kBtnGroupW + 8.0)
            return 0;
        const double xFromRight = barW - relX;
        if (xFromRight < 0.0 || xFromRight > kBtnGroupW)
            return 0;
        if (xFromRight <= kBtnWidth) return 3;            // Close
        if (xFromRight <= kBtnWidth * 2.0) return 2;      // Maximize / Restore
        return 1;                                         // Minimize
    }

    void setHover(int hov) {
        if (hov != m_hoverBtn) {
            m_hoverBtn = hov;
            damageEntire();
        }
    }

    void updateHover(const Vector2D& pos) {
        auto w = m_win.lock();
        if (!w || !visible()) {
            setHover(0);
            return;
        }
        const CBox box = assignedBoxGlobal();
        const double relX = pos.x - box.x;
        const double relY = pos.y - box.y;
        const bool inside = relX >= 0.0 && relX <= box.w && relY >= 0.0 && relY <= box.h;
        setHover(inside ? hitButton(relX, box.w) : 0);
    }

    void endDragIfActive() {
        if (!m_dragging) return;
        m_dragging = false;
        auto w = m_win.lock();
        if (w && g_layoutManager->dragController()->target() == w->layoutTarget())
            g_layoutManager->endDragTarget();
    }

    void toggleMaximize(PHLWINDOW w) {
        const auto modes  = Fullscreen::controller()->getFullscreenModes(w);
        const auto target = (modes.internal == Fullscreen::FSMODE_MAXIMIZED) ? Fullscreen::FSMODE_NONE : Fullscreen::FSMODE_MAXIMIZED;
        Fullscreen::controller()->setFullscreenMode(w, target, target);
    }

    void minimizeWindow(PHLWINDOW w) {
        const auto addr = std::format("0x{:x}", reinterpret_cast<uintptr_t>(w.get()));
        if (w->m_workspace) {
            const auto wsId = w->m_workspace->id();
            if (const auto* num = std::get_if<Workspace::SWorkspaceNumberedID>(&wsId); num && num->value > 0) {
                HyprlandAPI::invokeHyprctlCommand(
                    "dispatch",
                    std::format(R"(hl.dsp.window.tag({{ tag = "+omarchy-minimized-from-{}", window = "address:{}" }}))", num->value, addr));
            }
        }
        HyprlandAPI::invokeHyprctlCommand(
            "dispatch",
            std::format(R"(hl.dsp.window.move({{ workspace = "special:minimized", follow = false, window = "address:{}" }}))", addr));
    }

    bool onInputOnDeco(const eInputType type, const Vector2D& mouseCoords, std::any data) override {
        auto w = m_win.lock();
        if (!w || !visible())
            return false;
        const CBox box = assignedBoxGlobal();
        const double relX = mouseCoords.x - box.x;
        const double relY = mouseCoords.y - box.y;
        const bool inside = relX >= 0.0 && relX <= box.w && relY >= 0.0 && relY <= box.h;

        if (type == INPUT_TYPE_MOTION) {
            const int hov = inside ? hitButton(relX, box.w) : 0;
            if (hov != m_hoverBtn) {
                m_hoverBtn = hov;
                damageEntire();
            }
            return inside;
        }
        if (type == INPUT_TYPE_DRAG_START) {
            if (!inside || hitButton(relX, box.w) != 0)
                return false;
            if (!g_layoutManager->dragController()->target())
                g_layoutManager->beginDragTarget(w->layoutTarget(), MBIND_MOVE);
            m_dragging = true;
            if (!Desktop::focusState()->isWindowActive(w))
                Desktop::focusState()->rawWindowFocus(w, Desktop::FOCUS_REASON_CLICK);
            return true;
        }
        if (type == INPUT_TYPE_BUTTON) {
            const auto& e = std::any_cast<const IPointer::SButtonEvent&>(data);
            if (e.button != kBtnLeft)
                return inside;
            const int btn = inside ? hitButton(relX, box.w) : 0;
            if (e.state == WL_POINTER_BUTTON_STATE_PRESSED) {
                if (!Desktop::focusState()->isWindowActive(w))
                    Desktop::focusState()->rawWindowFocus(w, Desktop::FOCUS_REASON_CLICK_DOWN);
                if (w->isFloating())
                    Desktop::windowState()->raise(w);
                m_pressedBtn = btn;
                if (btn == 0 && inside) {
                    const auto now = std::chrono::steady_clock::now();
                    if (m_lastClickAt.time_since_epoch().count() > 0 &&
                        std::chrono::duration_cast<std::chrono::milliseconds>(now - m_lastClickAt).count() < 350) {
                        m_lastClickAt = {};
                        endDragIfActive();
                        toggleMaximize(w);
                    } else {
                        m_lastClickAt = now;
                        if (!g_layoutManager->dragController()->target())
                            g_layoutManager->beginDragTarget(w->layoutTarget(), MBIND_MOVE);
                        m_dragging = true;
                    }
                }
                return true;
            }
            if (e.state == WL_POINTER_BUTTON_STATE_RELEASED) {
                endDragIfActive();
                const int pressed = m_pressedBtn;
                m_pressedBtn = 0;
                if (pressed != 0 && pressed == btn) {
                    if (pressed == 1) minimizeWindow(w);
                    else if (pressed == 2) toggleMaximize(w);
                    else if (pressed == 3) w->sendClose();
                }
                return true;
            }
        }
        return false;
    }

    void renderTexture(int wPx, int hPx, float scale, const std::string& title, bool focused, bool flat, bool light, int hoverBtn) {
        cairo_surface_t* surf = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, wPx, hPx);
        cairo_t* cr = cairo_create(surf);
        cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
        cairo_set_source_rgba(cr, 0, 0, 0, 0);
        cairo_paint(cr);
        cairo_set_operator(cr, CAIRO_OPERATOR_OVER);

        cairo_scale(cr, scale, scale);
        const double W = wPx / scale;
        const double H = hPx / scale;

        // Top corners: 2 px when floating, 0 px when maximized (extension/stylesheet.css:18-20).
        auto pathBar = [&](double inset) {
            const double x = inset, y = inset, rw = W - inset * 2.0, rh = H - inset;
            const double r = flat ? 0.0 : 2.0;
            cairo_new_sub_path(cr);
            cairo_arc(cr, x + rw - r, y + r, r, -M_PI_2, 0.0);
            cairo_line_to(cr, x + rw, y + rh);
            cairo_line_to(cr, x, y + rh);
            cairo_arc(cr, x + r, y + r, r, M_PI, 3.0 * M_PI_2);
            cairo_close_path(cr);
        };

        pathBar(0.0);
        if (light) cairo_set_source_rgb(cr, 0xf3 / 255.0, 0xf3 / 255.0, 0xf3 / 255.0);
        else       cairo_set_source_rgb(cr, 0x20 / 255.0, 0x20 / 255.0, 0x24 / 255.0);
        cairo_fill(cr);

        // Button hover background (clipped to bar shape so close hover respects 1 px top-right corner).
        if (hoverBtn >= 1 && hoverBtn <= 3 && W >= kBtnGroupW + 8.0) {
            cairo_save(cr);
            pathBar(0.0);
            cairo_clip(cr);
            const double bx = W - (4 - hoverBtn) * kBtnWidth;
            if (hoverBtn == 3) cairo_set_source_rgb(cr, 0xc4 / 255.0, 0x2b / 255.0, 0x1c / 255.0);
            else if (light)    cairo_set_source_rgba(cr, 0, 0, 0, 0.06);
            else               cairo_set_source_rgba(cr, 1, 1, 1, 0.09);
            cairo_rectangle(cr, bx, 0.0, kBtnWidth, H);
            cairo_fill(cr);
            cairo_restore(cr);
        }

        // Border (top/left/right normal, or 1 px bottom divider when flat).
        cairo_set_line_width(cr, 1.0);
        if (flat) {
            if (light) cairo_set_source_rgba(cr, 0, 0, 0, 0.08);
            else       cairo_set_source_rgba(cr, 1, 1, 1, 0.08);
            cairo_move_to(cr, 0.0, H - 0.5);
            cairo_line_to(cr, W, H - 0.5);
            cairo_stroke(cr);
        } else {
            if (light) cairo_set_source_rgba(cr, 0, 0, 0, 0.09);
            else       cairo_set_source_rgba(cr, 1, 1, 1, 0.09);
            const double r = 2.0;
            cairo_new_path(cr);
            cairo_move_to(cr, 0.5, H);
            cairo_line_to(cr, 0.5, r);
            cairo_arc(cr, r + 0.5, r + 0.5, r, M_PI, 3.0 * M_PI_2);
            cairo_line_to(cr, W - r - 0.5, 0.5);
            cairo_arc(cr, W - r - 0.5, r + 0.5, r, -M_PI_2, 0.0);
            cairo_line_to(cr, W - 0.5, H);
            cairo_stroke(cr);
        }

        // Title text (12 px, ellipsized cleanly before buttons).
        const double maxTextW = std::max(0.0, W - kBtnGroupW - 24.0);
        if (!title.empty() && maxTextW > 4.0) {
            PangoLayout* layout = pango_cairo_create_layout(cr);
            PangoFontDescription* desc = pango_font_description_new();
            pango_font_description_set_family(desc, "Segoe UI, Liberation Sans, sans-serif");
            pango_font_description_set_absolute_size(desc, 12.0 * PANGO_SCALE);
            pango_layout_set_font_description(layout, desc);
            pango_font_description_free(desc);
            pango_layout_set_text(layout, title.c_str(), static_cast<int>(title.size()));
            pango_layout_set_single_paragraph_mode(layout, TRUE);
            pango_layout_set_ellipsize(layout, PANGO_ELLIPSIZE_END);
            pango_layout_set_width(layout, static_cast<int>(maxTextW * PANGO_SCALE));

            int tw = 0, th = 0;
            pango_layout_get_pixel_size(layout, &tw, &th);
            if (light) {
                if (focused) cairo_set_source_rgb(cr, 0x19 / 255.0, 0x19 / 255.0, 0x19 / 255.0);
                else         cairo_set_source_rgba(cr, 0x19 / 255.0, 0x19 / 255.0, 0x19 / 255.0, 0.60);
            } else {
                if (focused) cairo_set_source_rgb(cr, 1, 1, 1);
                else         cairo_set_source_rgba(cr, 1, 1, 1, 0.65);
            }
            cairo_move_to(cr, 12.0, std::floor((H - th) * 0.5));
            pango_cairo_show_layout(cr, layout);
            g_object_unref(layout);
        }

        // Caption glyphs (10x10 centered in each 46x32 button cell).
        if (W >= kBtnGroupW + 8.0) {
            auto setFg = [&](bool isClose) {
                if (isClose && hoverBtn == 3) { cairo_set_source_rgb(cr, 1, 1, 1); return; }
                if (light) cairo_set_source_rgba(cr, 0x19 / 255.0, 0x19 / 255.0, 0x19 / 255.0, focused ? 1.0 : 0.60);
                else       cairo_set_source_rgba(cr, 1, 1, 1, focused ? 1.0 : 0.65);
            };
            cairo_set_line_width(cr, 1.0);
            const double cy = std::floor(H * 0.5) + 0.5;

            // Minimize (_)
            setFg(false);
            double cx = W - kBtnWidth * 2.5;
            cairo_move_to(cr, cx - 5.0, cy);
            cairo_line_to(cr, cx + 5.0, cy);
            cairo_stroke(cr);

            // Maximize / Restore
            cx = W - kBtnWidth * 1.5;
            if (flat) {
                cairo_rectangle(cr, cx - 3.5, cy - 5.0, 7.0, 7.0);
                cairo_stroke(cr);
                cairo_rectangle(cr, cx - 5.0, cy - 3.0, 7.0, 7.0);
                if (light) cairo_set_source_rgb(cr, 0xf3 / 255.0, 0xf3 / 255.0, 0xf3 / 255.0);
                else       cairo_set_source_rgb(cr, 0x20 / 255.0, 0x20 / 255.0, 0x24 / 255.0);
                cairo_fill_preserve(cr);
                setFg(false);
                cairo_stroke(cr);
            } else {
                cairo_rectangle(cr, cx - 4.5, cy - 4.5, 9.0, 9.0);
                cairo_stroke(cr);
            }

            // Close (x)
            setFg(true);
            cx = W - kBtnWidth * 0.5;
            cairo_move_to(cr, cx - 4.5, cy - 4.5);
            cairo_line_to(cr, cx + 4.5, cy + 4.5);
            cairo_move_to(cr, cx + 4.5, cy - 4.5);
            cairo_line_to(cr, cx - 4.5, cy + 4.5);
            cairo_stroke(cr);
        }

        cairo_surface_flush(surf);
        m_tex = g_pHyprRenderer->createTexture(surf);
        cairo_destroy(cr);
        cairo_surface_destroy(surf);
    }

    void draw(Render::CRenderContext& ctx, PHLMONITOR pMonitor, float const& a, const Render::SWindowRenderPresentation& presentation) override {
        auto w = m_win.lock();
        if (!w || !pMonitor)
            return;

        const auto now = std::chrono::steady_clock::now();
        if (m_lastCfgCheck.time_since_epoch().count() == 0 ||
            std::chrono::duration_cast<std::chrono::milliseconds>(now - m_lastCfgCheck).count() >= 500) {
            m_lastCfgCheck = now;
            g_cfg.load();
        }

        const bool vis = visible();
        if (!m_lastVisible.has_value() || *m_lastVisible != vis) {
            m_lastVisible = vis;
            g_pDecorationPositioner->repositionDeco(this);
        }
        if (!vis)
            return;

        CBox box = assignedBoxGlobal(presentation);
        box.translate(presentation.floatingOffset - pMonitor->m_position);
        box.scale(pMonitor->m_scale).round();
        if (box.w < 2.0 || box.h < 2.0)
            return;

        const bool focused = Desktop::focusState()->isWindowActive(w);
        const bool flat    = Fullscreen::controller()->getFullscreenModes(w).internal == Fullscreen::FSMODE_MAXIMIZED;
        const bool light   = g_cfg.light;
        const std::string title = w->metadata().title();
        const int wPx = static_cast<int>(box.w);
        const int hPx = static_cast<int>(box.h);

        if (!m_tex || !m_tex->ok() || wPx != m_texW || hPx != m_texH || pMonitor->m_scale != m_texScale ||
            title != m_texTitle || focused != m_texFocused || flat != m_texFlat || light != m_texLight || m_hoverBtn != m_texHover) {
            m_texW = wPx; m_texH = hPx; m_texScale = pMonitor->m_scale;
            m_texTitle = title; m_texFocused = focused; m_texFlat = flat; m_texLight = light; m_texHover = m_hoverBtn;
            renderTexture(wPx, hPx, pMonitor->m_scale, title, focused, flat, light, m_hoverBtn);
        }

        if (m_tex && m_tex->ok()) {
            CTexPassElement::SRenderData data;
            data.tex                   = m_tex;
            data.box                   = box;
            data.a                     = a;
            data.workspacePresentation = presentation;
            g_pHyprRenderer->addPassElement(ctx, makeUnique<CTexPassElement>(data));
        }
    }

  private:
    PHLWINDOWREF m_win;
    CBox         m_assignedBox{};
    SP<Render::ITexture> m_tex;
    int          m_texW = 0, m_texH = 0, m_texHover = -1;
    float        m_texScale = 0.F;
    std::string  m_texTitle;
    bool         m_texFocused = false, m_texFlat = false, m_texLight = false;
    std::optional<bool> m_lastVisible;
    std::chrono::steady_clock::time_point m_lastCfgCheck{};
    std::chrono::steady_clock::time_point m_lastClickAt{};
    int          m_hoverBtn = 0;
    int          m_pressedBtn = 0;
    bool         m_dragging = false;
};

inline std::vector<WP<CWinPointTitlebar>> g_bars;
inline CHyprSignalListener g_winOpenListener;
inline CHyprSignalListener g_winOpenLateListener;
inline CHyprSignalListener g_winClassListener;
inline CHyprSignalListener g_winTitleListener;
inline CHyprSignalListener g_winActiveListener;
inline CHyprSignalListener g_mouseMoveListener;
inline CHyprSignalListener g_mouseBtnListener;

inline void pruneBars() {
    std::erase_if(g_bars, [](const WP<CWinPointTitlebar>& b) { return b.expired(); });
}

inline bool hasBar(PHLWINDOW w) {
    pruneBars();
    for (const auto& d : w->presentation().decorations()) {
        if (dynamic_cast<CWinPointTitlebar*>(d.get()))
            return true;
    }
    return false;
}

inline void ensureBar(PHLWINDOW w) {
    if (!w || !g_handle)
        return;
    g_cfg.load();
    if (!g_cfg.eligible(w))
        return;
    g_x11.refresh(w);
    if (hasBar(w))
        return;
    auto bar = makeShared<CWinPointTitlebar>(w);
    g_bars.emplace_back(bar);
    HyprlandAPI::addWindowDecoration(g_handle, w, std::move(bar));
}

inline void fitNewWindow(PHLWINDOW w) {
    if (w && w->mapped() && !omarchyOverlay(w))
        wp_bounds::fitOnOpen(w, !disabled() && g_cfg.matches(w) ? kBarHeight : 0.);
}

// openLate runs after Hyprland has applied placement and fullscreen rules.
// Include WinPoint and CSD windows, and never re-clamp a user move on focus,
// class updates or a plugin reload. X11 can still be waiting for its frame hints.
inline void onOpenLate(PHLWINDOW w) {
    if (!w || !w->layoutTarget() || !w->layoutTarget()->floating())
        return;
    if (w->backend().isX11()) {
        const auto initial = w->layoutTarget()->position();
        if (g_x11.deferOpen(w, [weak = PHLWINDOWREF{w}, monitor = w->m_monitor, initial] {
                if (auto win = weak.lock(); win && win->m_monitor == monitor && win->layoutTarget() &&
                    win->layoutTarget()->position() == initial)
                    fitNewWindow(win);
            }))
            return;
    }
    fitNewWindow(w);
}

inline void init(HANDLE handle) {
    g_handle = handle;
    g_cfg.load();
    for (const auto& w : Desktop::windowState()->windows())
        ensureBar(w);
    g_winOpenListener   = Event::bus()->m_events.window.open.listen([](PHLWINDOW w) { ensureBar(w); });
    g_winOpenLateListener = Event::bus()->m_events.window.openLate.listen(onOpenLate);
    g_winClassListener  = Event::bus()->m_events.window.class_.listen([](PHLWINDOW w) { ensureBar(w); });
    g_winTitleListener  = Event::bus()->m_events.window.title.listen([](PHLWINDOW w) {
        if (!w) return;
        for (const auto& d : w->presentation().decorations()) {
            if (auto* tb = dynamic_cast<CWinPointTitlebar*>(d.get()))
                tb->damageEntire();
        }
    });
    g_winActiveListener = Event::bus()->m_events.window.active.listen([](PHLWINDOW w, Desktop::eFocusReason) {
        g_x11.refresh(w);
        pruneBars();
        for (const auto& b : g_bars) {
            if (auto bar = b.lock()) {
                bar->setHover(0);
                bar->damageEntire();
            }
        }
    });
    g_mouseMoveListener = Event::bus()->m_events.input.mouse.move.listen([](Vector2D pos, Event::SCallbackInfo&) {
        pruneBars();
        for (const auto& b : g_bars) {
            if (auto bar = b.lock())
                bar->updateHover(pos);
        }
    });
    g_mouseBtnListener = Event::bus()->m_events.input.mouse.button.listen([](IPointer::SButtonEvent e, Event::SCallbackInfo&) {
        if (e.state != WL_POINTER_BUTTON_STATE_RELEASED || e.button != kBtnLeft)
            return;
        pruneBars();
        for (const auto& b : g_bars) {
            if (auto bar = b.lock())
                bar->endDragIfActive();
        }
    });
}

inline void shutdown() {
    g_x11.shutdown();
    g_winOpenListener.reset();
    g_winOpenLateListener.reset();
    g_winClassListener.reset();
    g_winTitleListener.reset();
    g_winActiveListener.reset();
    g_mouseMoveListener.reset();
    g_mouseBtnListener.reset();
    pruneBars();
    for (const auto& b : g_bars) {
        if (auto bar = b.lock(); bar && g_handle)
            HyprlandAPI::removeWindowDecoration(g_handle, bar.get());
    }
    g_bars.clear();
    g_handle = nullptr;
}

} // namespace wp_titlebar
