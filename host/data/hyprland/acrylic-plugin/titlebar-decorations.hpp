// Which side is expected to provide a window frame? Match a single toplevel,
// never a PID. One app can open a decorated main window and an unframed popup.
#pragma once

#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <functional>
#include <string_view>
#include <utility>
#include <vector>

#include "titlebar-policy.hpp"
#include <Compositor.hpp>
#include <protocols/core/Compositor.hpp>
#ifndef NO_XWAYLAND
#include <xcb/xcbext.h>
#endif

namespace wp_titlebar {

// Match the stock Omarchy 4.6.1 workspace-modes.lua overlay exclusions.
// Browsers and web apps negotiate their frame separately per toplevel.
inline bool omarchyOverlay(PHLWINDOW w) {
    if (w->m_ruleApplicator) {
        const auto& tags = w->m_ruleApplicator->m_tagKeeper.getTags();
        if (tags.contains("pip") || tags.contains("pip*"))
            return true;
    }
    return overlayClass(w->metadata().appID(), w->metadata().title());
}

inline bool waylandServerBar(const SP<CWLSurfaceResource>& surface) {
    if (!surface || !surface->m_role || surface->m_role->role() != SURFACE_ROLE_XDG_SHELL)
        return false;
    const auto xdg = static_cast<CXDGSurfaceRole*>(surface->m_role.get())->m_xdgSurface.lock();
    if (!xdg || !xdg->m_toplevel)
        return false;
    const auto top = xdg->m_toplevel.lock();
    if (!top || !top->m_resource)
        return false;

    // Hyprland 0.57.2 sends SERVER_SIDE even to clients asking for CSD.
    // Respect that client request and any conflicting legacy KDE hint.
    bool server = false;
    if (PROTO::xdgDecoration) {
        const auto& decos = PROTO::xdgDecoration->m_decorations;
        if (const auto it = decos.find(top->m_resource->resource()); it != decos.end()) {
            const auto& deco = it->second;
            if (!deco || !acceptsServerFrame(ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE, deco->mostRecentlySent,
                                              deco->mostRecentlyRequested, deco->mostRecentlyRequested != 0))
                return false;
            server = true;
        }
    }
    if (PROTO::serverDecorationKDE) {
        for (const auto& deco : PROTO::serverDecorationKDE->m_decos) {
            if (!deco || deco->m_surf != surface)
                continue;
            if (!acceptsServerFrame(ORG_KDE_KWIN_SERVER_DECORATION_MODE_SERVER, deco->m_mostRecentlySent,
                                    deco->m_mostRecentlyRequested, deco->m_requestsSent != 0))
                return false;
            server = true;
        }
    }
    // No decoration object means the client is responsible for its frame.
    return server;
}

#ifndef NO_XWAYLAND
// The X11 backend does not expose Motif hints. Issue checked, asynchronous
// queries on open and activation. Never wait for X11 or query from draw().
class X11Hints {
    struct Entry {
        PHLWINDOWREF window;
        uint32_t     xid;
        unsigned     motif = 0, gtk = 0;
        bool         lookingUpAtom = true, wantsTitle = false, clientFrame = true, visible = false;
        int          attempts = 0;
        std::function<void()> onOpen{};
    };
    std::vector<Entry> entries;
    xcb_connection_t* connection = nullptr;
    wl_event_source*  timer = nullptr;

    static xcb_connection_t* currentConnection() {
        return g_pXWayland && g_pXWayland->m_wm ? g_pXWayland->m_wm->getConnection() : nullptr;
    }

    void discard(Entry& e) {
        if (connection && connection == currentConnection()) {
            if (e.motif) xcb_discard_reply(connection, e.motif);
            if (e.gtk) xcb_discard_reply(connection, e.gtk);
        }
        e.motif = e.gtk = 0;
    }

    // Poll only our cookies. A closed window or failed request stays undecorated.
    bool poll(Entry& e) {
        void* reply = nullptr;
        if (e.motif && xcb_poll_for_reply(connection, e.motif, &reply, nullptr)) {
            e.motif = 0;
            auto* p = static_cast<xcb_get_property_reply_t*>(reply);
            if (p && p->format == 32 && p->value_len == 5 && !p->bytes_after) {
                const auto* hints = static_cast<const uint32_t*>(xcb_get_property_value(p));
                e.wantsTitle = motifWantsTitle(hints[0], hints[2]);
            }
            std::free(p);
            reply = nullptr;
        }
        if (e.gtk && xcb_poll_for_reply(connection, e.gtk, &reply, nullptr)) {
            e.gtk = 0;
            if (reply && e.lookingUpAtom) {
                e.lookingUpAtom = false;
                const auto atom = static_cast<xcb_intern_atom_reply_t*>(reply)->atom;
                if (atom == XCB_ATOM_NONE)
                    e.clientFrame = false;
                else {
                    e.gtk = xcb_get_property(connection, false, e.xid, atom, XCB_GET_PROPERTY_TYPE_ANY, 0, 0).sequence;
                    xcb_flush(connection);
                }
            } else if (reply)
                e.clientFrame = static_cast<xcb_get_property_reply_t*>(reply)->type != XCB_ATOM_NONE;
            std::free(reply);
        }
        if (e.motif || e.gtk) {
            if (++e.attempts < 30)
                return true;
            discard(e);
            e.wantsTitle = false;
        }
        const bool visible = e.wantsTitle && !e.clientFrame;
        if (e.visible != visible) {
            e.visible = visible;
            if (auto w = e.window.lock())
                g_pHyprRenderer->damageWindow(w);
        }
        return false;
    }

    void update() {
        if (!connection || connection != currentConnection() || xcb_connection_has_error(connection)) {
            entries.clear();
            return;
        }
        bool pending = false;
        std::vector<std::function<void()>> ready;
        for (auto& e : entries) {
            if (!e.motif && !e.gtk) continue;
            if (poll(e))
                pending = true;
            else if (e.onOpen)
                ready.emplace_back(std::exchange(e.onOpen, {}));
        }
        if (pending)
            wl_event_source_timer_update(timer, 12);
        // Setting geometry can emit window events, so finish the iteration first.
        for (const auto& callback : ready)
            callback();
    }

  public:
    void refresh(PHLWINDOW w) {
        if (!w || !w->backend().isX11() || w->backend().traits().overrideRedirect)
            return;
        if (const auto c = currentConnection(); c != connection) {
            entries.clear();
            connection = c;
        }
        const auto atom = HYPRATOMS.find("_MOTIF_WM_HINTS");
        const auto xid = static_cast<uint32_t>(w->backend().clientID().id);
        if (!connection || !xid || atom == HYPRATOMS.end() || !atom->second || !g_pCompositor || !g_pCompositor->m_wlEventLoop)
            return;
        if (!timer)
            timer = wl_event_loop_add_timer(g_pCompositor->m_wlEventLoop, [](void* data) {
                static_cast<X11Hints*>(data)->update();
                return 0;
            }, this);
        if (!timer)
            return;
        std::erase_if(entries, [this](Entry& e) {
            if (!e.window.expired()) return false;
            discard(e);
            return true;
        });
        auto it = std::find_if(entries.begin(), entries.end(), [&w](const Entry& e) { return e.window == w; });
        if (it != entries.end() && (it->motif || it->gtk))
            return;
        auto& e = it != entries.end() ? *it : entries.emplace_back(Entry{w, xid});
        e = Entry{.window = w, .xid = xid, .visible = e.visible};
        e.motif = xcb_get_property(connection, false, xid, atom->second, atom->second, 0, 5).sequence;
        constexpr char extents[] = "_GTK_FRAME_EXTENTS";
        e.gtk = xcb_intern_atom(connection, true, sizeof(extents) - 1, extents).sequence;
        xcb_flush(connection);
        wl_event_source_timer_update(timer, 12);
    }

    bool serverBar(PHLWINDOW w) const {
        return std::any_of(entries.begin(), entries.end(), [&w](const Entry& e) { return e.window == w && e.visible; });
    }

    bool deferOpen(PHLWINDOW w, std::function<void()> fn) {
        for (auto& e : entries) {
            if (e.window == w && (e.motif || e.gtk)) {
                e.onOpen = std::move(fn);
                return true;
            }
        }
        return false;
    }

    void shutdown() {
        if (timer)
            wl_event_source_remove(timer);
        timer = nullptr;
        for (auto& e : entries)
            discard(e);
        entries.clear();
        connection = nullptr;
    }
};
#else
struct X11Hints {
    void refresh(PHLWINDOW) {}
    bool serverBar(PHLWINDOW) const { return false; }
    bool deferOpen(PHLWINDOW, std::function<void()>) { return false; }
    void shutdown() {}
};
#endif

inline X11Hints g_x11;
} // namespace wp_titlebar
