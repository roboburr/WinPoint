// WinPoint live window previews for Hyprland 0.57+ (mirrors extension/cloneBridge.js).
// Reads active slot rectangles written by win11-panel (`windows.clones`) from
// `$XDG_RUNTIME_DIR/win11-gnome/clone-slots.txt` (mtime-cached) and draws each target
// window's live Wayland surface tree (main surface + video/UI subsurfaces) directly in
// `RENDER_LAST_MOMENT` via `CTexPassElement`, including minimized and off-workspace windows.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <sstream>
#include <string>
#include <string_view>
#include <sys/stat.h>
#include <unistd.h>
#include <unordered_map>
#include <unordered_set>
#include <vector>

#include <desktop/state/ViewState.hpp>
#include <desktop/view/LayerSurface.hpp>
#include <desktop/view/Popup.hpp>
#include <desktop/view/WLSurface.hpp>
#include <desktop/view/window/Window.hpp>
#include <event/EventBus.hpp>
#include <helpers/time/Time.hpp>
#include <output/Monitor.hpp>
#include <protocols/core/Compositor.hpp>
#include <render/Context.hpp>
#include <render/Renderer.hpp>
#include <render/pass/TexPassElement.hpp>

namespace wp_clones {

struct Slot {
    uintptr_t addr = 0;
    double    x    = 0.0;
    double    y    = 0.0;
    double    w    = 0.0;
    double    h    = 0.0;
};

struct SurfaceReq {
    std::string       name; // "taskview" or "taskbar"
    int64_t           monIdx = -1; // -1 means primary / any matching
    double            pw = 0.0;
    double            ph = 0.0;
    std::vector<Slot> slots;
};

inline std::vector<SurfaceReq>          g_surfaces;
inline time_t                           g_mtime = 0;
inline long                             g_mtimNsec = 0;
inline off_t                            g_size = -1;
inline bool                             g_hadFile = false;
inline std::vector<CBox>                g_prevBoxes;
inline std::vector<CBox>                g_curBoxes;
inline std::vector<CHyprSignalListener> g_commitListeners;
inline std::unordered_set<uintptr_t>    g_watchedWindows;
inline std::unordered_map<uintptr_t, std::vector<CBox>> g_winBoxes;
inline CHyprSignalListener              g_renderStageListener;

inline std::string runtimeDir() {
    if (const char* xdg = std::getenv("XDG_RUNTIME_DIR"); xdg && *xdg)
        return std::string(xdg) + "/win11-gnome";
    return "/run/user/" + std::to_string(::geteuid()) + "/win11-gnome";
}

inline std::string slotsPath() {
    return runtimeDir() + "/clone-slots.txt";
}

inline std::string readyPath() {
    return runtimeDir() + "/clones-ready";
}

inline void writeReady() {
    const std::string dir = runtimeDir();
    ::mkdir(dir.c_str(), 0700);
    const std::string path = readyPath();
    if (FILE* f = std::fopen(path.c_str(), "w")) {
        std::fprintf(f, "%d\n", static_cast<int>(::getpid()));
        std::fclose(f);
    }
}

inline void removeReady() {
    ::unlink(readyPath().c_str());
}

inline void damageList(const std::vector<CBox>& boxes) {
    if (!g_pHyprRenderer)
        return;
    for (const auto& b : boxes) {
        if (b.w > 0 && b.h > 0) {
            CBox padded = b;
            padded.expand(4.0);
            g_pHyprRenderer->damageBox(padded);
        }
    }
}

inline uintptr_t parseHexAddr(const std::string& s) {
    if (s.empty())
        return 0;
    try {
        size_t idx = 0;
        unsigned long long v = std::stoull(s, &idx, 0);
        return idx > 0 ? static_cast<uintptr_t>(v) : 0;
    } catch (...) {
        return 0;
    }
}

inline void loadSlotsIfChanged() {
    struct stat st{};
    const std::string path = slotsPath();
    if (::stat(path.c_str(), &st) != 0) {
        if (g_hadFile || !g_surfaces.empty()) {
            g_hadFile = false;
            g_mtime = 0;
            g_mtimNsec = 0;
            g_size = -1;
            g_surfaces.clear();
            g_commitListeners.clear();
            g_watchedWindows.clear();
            g_winBoxes.clear();
            damageList(g_prevBoxes);
            g_prevBoxes.clear();
        }
        return;
    }
    if (g_hadFile && st.st_mtime == g_mtime && st.st_mtim.tv_nsec == g_mtimNsec && st.st_size == g_size)
        return;

    g_hadFile = true;
    g_mtime = st.st_mtime;
    g_mtimNsec = st.st_mtim.tv_nsec;
    g_size = st.st_size;

    std::vector<SurfaceReq> next;
    if (FILE* f = std::fopen(path.c_str(), "r")) {
        char buf[512];
        SurfaceReq* cur = nullptr;
        while (std::fgets(buf, sizeof(buf), f)) {
            std::istringstream iss(buf);
            std::string tok;
            if (!(iss >> tok))
                continue;
            if (tok == "surface") {
                SurfaceReq req;
                if (!(iss >> req.name >> req.monIdx >> req.pw >> req.ph))
                    continue;
                if (req.name != "taskview" && req.name != "taskbar")
                    continue;
                next.push_back(std::move(req));
                cur = &next.back();
            } else if (cur) {
                Slot sl;
                sl.addr = parseHexAddr(tok);
                if (sl.addr && (iss >> sl.x >> sl.y >> sl.w >> sl.h) && sl.w >= 16.0 && sl.h >= 12.0)
                    cur->slots.push_back(sl);
            }
        }
        std::fclose(f);
    }

    damageList(g_prevBoxes);
    g_surfaces = std::move(next);
    // Force re-subscribing commit listeners on next render when slots changed.
    g_commitListeners.clear();
    g_watchedWindows.clear();
    g_winBoxes.clear();
}

inline PHLWINDOW findWindow(uintptr_t addr) {
    if (!addr)
        return nullptr;
    for (const auto& w : Desktop::viewState()->windows()) {
        if (w && reinterpret_cast<uintptr_t>(w.get()) == addr)
            return w;
    }
    return nullptr;
}

inline std::optional<Vector2D> findPopupOrigin(PHLMONITOR mon, const SurfaceReq& req, Vector2D& outSize) {
    if (!mon)
        return std::nullopt;
    for (const auto& lsRef : mon->m_layerSurfaceLayers[2]) {
        auto ls = lsRef.lock();
        if (!ls)
            continue;
        if (req.monIdx < 0) {
            if (ls->m_namespace != "win11-panel")
                continue;
        } else {
            if (ls->m_namespace != "win11-panel" && !ls->m_namespace.starts_with("win11-taskbar"))
                continue;
        }
        auto head = ls->popupHead();
        if (!head)
            continue;
        std::optional<Vector2D> found;
        head->breadthfirst(
            [&](SP<Desktop::View::CPopup> p, void*) {
                if (!p || !p->mapped() || p->inert())
                    return;
                const auto sz = p->size();
                if (sz.x < 16.0 || sz.y < 12.0)
                    return;
                found = p->coordsGlobal();
                outSize = sz;
            },
            nullptr);
        if (found)
            return found;
    }
    return std::nullopt;
}

inline void watchWindowCommits(uintptr_t addr, const PHLWINDOW& w) {
    if (!w || g_watchedWindows.contains(addr))
        return;
    auto wl = w->wlSurface();
    if (!wl)
        return;
    auto root = wl->resource();
    if (!root)
        return;
    g_watchedWindows.insert(addr);
    root->breadthfirst(
        [addr](SP<CWLSurfaceResource> s, const Vector2D&, void*) {
            if (!s)
                return;
            g_commitListeners.push_back(s->m_events.commit.listen([addr]() {
                auto it = g_winBoxes.find(addr);
                if (it == g_winBoxes.end())
                    return;
                damageList(it->second);
            }));
        },
        nullptr);
}

inline void onRenderLastMoment(PHLMONITOR mon, Render::CRenderContext& ctx) {
    if (!mon)
        return;
    loadSlotsIfChanged();
    if (g_surfaces.empty()) {
        if (!g_prevBoxes.empty()) {
            damageList(g_prevBoxes);
            g_prevBoxes.clear();
        }
        return;
    }

    const double scale = mon->m_scale > 0.05 ? mon->m_scale : 1.0;
    const Vector2D monPos = mon->m_position;
    const auto now = Time::steadyNow();

    // Only replace previous boxes when drawing for the primary surface host monitor.
    std::vector<CBox> monBoxes;
    std::unordered_map<uintptr_t, std::vector<CBox>> nextWinBoxes;
    bool drewAny = false;

    for (const auto& req : g_surfaces) {
        if (req.slots.empty())
            continue;

        Vector2D origin = monPos;
        double sx = 1.0;
        double sy = 1.0;
        double radiusLogical = 6.0;

        if (req.name == "taskview") {
            bool hasPanel = false;
            for (const auto& lsRef : mon->m_layerSurfaceLayers[2]) {
                auto ls = lsRef.lock();
                if (ls && ls->m_namespace == "win11-panel") {
                    origin = ls->m_geometry.pos();
                    if (req.pw > 1.0 && ls->m_geometry.w > 1.0)
                        sx = ls->m_geometry.w / req.pw;
                    if (req.ph > 1.0 && ls->m_geometry.h > 1.0)
                        sy = ls->m_geometry.h / req.ph;
                    hasPanel = true;
                    break;
                }
            }
            if (!hasPanel)
                continue;
            radiusLogical = 6.0;
        } else {
            Vector2D popSize{};
            auto popOrigin = findPopupOrigin(mon, req, popSize);
            if (!popOrigin)
                continue;
            origin = *popOrigin;
            // GTK4 Popover size can include a tiny border/padding; match exact logical units when close.
            if (req.pw > 1.0 && std::abs(popSize.x - req.pw) > 2.0)
                sx = popSize.x / req.pw;
            if (req.ph > 1.0 && std::abs(popSize.y - req.ph) > 2.0)
                sy = popSize.y / req.ph;
            radiusLogical = 4.0;
        }

        for (const auto& sl : req.slots) {
            auto w = findWindow(sl.addr);
            if (!w)
                continue;
            auto wl = w->wlSurface();
            if (!wl)
                continue;
            auto root = wl->resource();
            if (!root)
                continue;

            const Vector2D rootSize = root->m_current.size;
            double winW = rootSize.x;
            double winH = rootSize.y;
            if (winW <= 1.0 || winH <= 1.0) {
                const auto reported = w->backend().reportedSize();
                winW = reported.x;
                winH = reported.y;
            }
            if (winW <= 1.0 || winH <= 1.0)
                continue;

            const double rx = origin.x - monPos.x + sl.x * sx;
            const double ry = origin.y - monPos.y + sl.y * sy;
            const double rw = sl.w * sx;
            const double rh = sl.h * sy;
            if (rw < 8.0 || rh < 8.0)
                continue;

            const double fit = std::min(rw / winW, rh / winH);
            const double dw = std::max(1.0, winW * fit);
            const double dh = std::max(1.0, winH * fit);
            const double dx = rx + (rw - dw) * 0.5;
            const double dy = ry + (rh - dh) * 0.5;

            const CBox globalBox{monPos.x + dx, monPos.y + dy, dw, dh};
            const CBox clipPx{
                std::round(dx * scale),
                std::round(dy * scale),
                std::round(dw * scale),
                std::round(dh * scale),
            };
            const int roundPx = static_cast<int>(std::lround(radiusLogical * scale));

            monBoxes.push_back(globalBox);
            nextWinBoxes[sl.addr].push_back(globalBox);
            watchWindowCommits(sl.addr, w);

            bool hasTex = false;
            root->breadthfirst(
                [&](SP<CWLSurfaceResource> s, const Vector2D& offset, void*) {
                    if (!s || !s->m_current.texture)
                        return;
                    const Vector2D sSize = s->m_current.size;
                    if (sSize.x < 1.0 || sSize.y < 1.0)
                        return;
                    hasTex = true;
                    // Keep occluded/minimized apps (e.g. YouTube in Chrome) advancing frames while cloned.
                    s->frame(now);

                    CTexPassElement::SRenderData data;
                    data.tex = s->m_current.texture;
                    data.box = CBox{
                        std::round((dx + offset.x * fit) * scale),
                        std::round((dy + offset.y * fit) * scale),
                        std::round(sSize.x * fit * scale),
                        std::round(sSize.y * fit * scale),
                    };
                    data.clipBox = clipPx;
                    data.round = (s == root) ? roundPx : 0;
                    data.roundingPower = 2.0f;
                    data.a = 1.0f;
                    data.overallA = 1.0f;
                    data.discardActive = false;
                    data.surface = s;
                    ctx.m_pass.add(makeUnique<CTexPassElement>(std::move(data)));
                },
                nullptr);

            if (hasTex)
                drewAny = true;
        }
    }

    if (drewAny || !monBoxes.empty()) {
        for (const auto& kv : nextWinBoxes)
            g_winBoxes[kv.first] = kv.second;
        g_prevBoxes = monBoxes;
    }
}

inline void init() {
    writeReady();
    g_renderStageListener = Event::bus()->m_events.render.stage.listen([](Event::SRenderStageEvent ev) {
        if (ev.stage != RENDER_LAST_MOMENT || !ev.context.has_value() || !ev.monitor)
            return;
        onRenderLastMoment(ev.monitor, ev.context->get());
    });
}

inline void shutdown() {
    g_renderStageListener.reset();
    g_commitListeners.clear();
    g_watchedWindows.clear();
    g_winBoxes.clear();
    damageList(g_prevBoxes);
    g_prevBoxes.clear();
    g_surfaces.clear();
    removeReady();
}

} // namespace wp_clones
