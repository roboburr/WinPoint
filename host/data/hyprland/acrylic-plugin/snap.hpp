// Edge snapping for both client-initiated Wayland moves and WinPoint title-bar drags.
#pragma once

#include "bounds.hpp"
#include "snap-geometry.hpp"
#include "titlebar.hpp"
#include <layout/space/Space.hpp>
#include <managers/fullscreen/FullscreenController.hpp>
#include <render/pass/BorderPassElement.hpp>
#include <render/pass/RectPassElement.hpp>
#include <state/MonitorState.hpp>

namespace wp_snap {

struct Drop {
    WP<Layout::ITarget> target;
    PHLWINDOWREF        window;
    PHLMONITORREF       monitor;
    PHLWORKSPACEREF     workspace;
    Edge                edge;
    CBox                frame;
    CBox                client;
};

inline std::optional<Vector2D> press;
inline std::optional<Drop>     preview;
inline bool                    moved = false, released = false;
inline CHyprColor              accent;
inline CHyprSignalListener     button, motion, ended, render, closeWindow, removeMonitor;

inline void show(std::optional<Drop> next) {
    // Let normal damage tracking repaint the overlay as the window moves below it.
    // Only invalidate the full rectangle when entering, changing or leaving a zone.
    if (preview && next && preview->monitor.lock() == next->monitor.lock() && preview->frame == next->frame) {
        preview = next;
        return;
    }
    if (preview)
        g_pHyprRenderer->damageBox(preview->frame);
    if (next) {
        const auto color = wp_titlebar::g_cfg.load().accent;
        accent = CHyprColor(0xff000000UL | color);
        g_pHyprRenderer->damageBox(next->frame);
    }
    preview = next;
}

inline void reset() {
    show(std::nullopt);
    press.reset();
    moved = released = false;
}

inline std::optional<Drop> candidate() {
    const auto& drag = g_layoutManager->dragController();
    if (!press || drag->mode() != MBIND_MOVE || !drag->dragThresholdReached() ||
        g_pSessionLockManager->isSessionLocked() || PROTO::inputCapture->isCaptured())
        return std::nullopt;
    const auto target = drag->target();
    if (!target || target->type() != Layout::TARGET_TYPE_WINDOW || !target->space())
        return std::nullopt;
    const auto pos = g_pInputManager->getMouseCoordsInternal();
    moved |= pos.distanceSq(*press) > 9;
    if (!moved)
        return std::nullopt;

    // A window's centre may still be on the previous output when the pointer crosses a seam.
    const auto mon = State::monitorState()->query().vec(pos).run();
    if (!mon || !mon->logicalBox().containsPoint(pos))
        return std::nullopt;
    const auto work = wp_bounds::workArea(mon);
    const auto edge = edgeAt(work, pos.x, pos.y);
    if (edge == Edge::None)
        return std::nullopt;
    const auto ws = mon->m_activeSpecialWorkspace ? mon->m_activeSpecialWorkspace : mon->m_activeWorkspace;
    const auto win = target->window();
    if (!ws || !ws->space() || !validMapped(win) || win->isHidden() || win->layoutTarget() != target ||
        (win->m_state & Desktop::View::WINDOW_STATE_PINNED) || win->m_ruleApplicator->keepAspectRatio().valueOrDefault())
        return std::nullopt;

    // Hyprland's floating geometry describes the client only. A server decoration
    // reserves space above it, whereas client-drawn title bars already fit inside it.
    const auto ext = win->getFullWindowReservedArea();
    const auto extra = ext.topLeft + ext.bottomRight;
    const auto min = target->minSize().value_or(Vector2D{1, 1}) + extra;
    const auto max = target->maxSize().value_or(Vector2D{INFINITY, INFINITY}) + extra;
    const auto frame = snapFrame(edge, work, min.x, min.y, max.x, max.y);
    if (!frame || frame->w <= extra.x || frame->h <= extra.y)
        return std::nullopt;
    return Drop{target, win, mon, ws, edge, *frame, CBox{frame->pos() + ext.topLeft, frame->size() - extra}};
}

inline void finish() {
    // Hyprland emits ended after it clears the target and restores any temporarily
    // floated tile. A cancelled drag or window closing must never commit a preview.
    const auto drop = released ? preview : std::nullopt;
    reset();
    if (!drop || g_pSessionLockManager->isSessionLocked() || PROTO::inputCapture->isCaptured())
        return;
    const auto win = drop->window.lock();
    const auto target = drop->target.lock();
    const auto mon = drop->monitor.lock();
    const auto ws = drop->workspace.lock();
    if (!validMapped(win) || win->isHidden() || !target || win->layoutTarget() != target ||
        !target->space() || !mon || !ws || !ws->space() ||
        (mon->m_activeSpecialWorkspace ? mon->m_activeSpecialWorkspace : mon->m_activeWorkspace) != ws)
        return;

    if (target->space() != ws->space())
        target->assignToSpace(ws->space());
    if (drop->edge == Edge::Maximize) {
        Fullscreen::controller()->setFullscreenMode(win, Fullscreen::FSMODE_MAXIMIZED, Fullscreen::FSMODE_MAXIMIZED);
        return;
    }
    if (!target->floating())
        g_layoutManager->changeFloatingMode(target);
    g_layoutManager->setTargetGeom(drop->client, target);
}

inline void draw(Event::SRenderStageEvent ev) {
    if (!preview || ev.stage != RENDER_POST_WINDOWS || !ev.context || !ev.monitor ||
        preview->monitor.lock() != ev.monitor || g_pSessionLockManager->isSessionLocked())
        return;
    auto& ctx = ev.context->get();
    if (ctx.m_mode != Render::RENDER_MODE_NORMAL || ctx.readOnlyEffects())
        return;
    // Match GNOME's WinPoint .tile-preview, under the panels and cursor.
    const auto scale = ev.monitor->m_scale;
    CRectPassElement::SRectData fill;
    fill.box = preview->frame.copy().translate(-ev.monitor->m_position).expand(-1).scale(scale).round();
    if (fill.box.w < 1 || fill.box.h < 1)
        return;
    fill.color = accent.modifyA(0.28F);
    fill.round = std::lround(7 * scale);
    ctx.m_pass.add(makeUnique<CRectPassElement>(fill));
    CBorderPassElement::SBorderData line;
    line.box = fill.box;
    line.grad1 = Config::CGradientValueData(accent);
    line.a = 0.85F;
    line.round = fill.round;
    line.outerRound = std::lround(8 * scale);
    ctx.m_pass.add(makeUnique<CBorderPassElement>(line));
}

inline void init() {
    // Register before the title bar: its button handler can synchronously end a move.
    button = Event::bus()->m_events.input.mouse.button.listen([](IPointer::SButtonEvent e, Event::SCallbackInfo& info) {
        if (e.button != BTN_LEFT)
            return;
        if (info.cancelled || e.state == WL_POINTER_BUTTON_STATE_PRESSED) {
            reset();
            if (!info.cancelled)
                press = g_pInputManager->getMouseCoordsInternal();
        } else if (press) {
            show(candidate());
            press.reset();
            released = preview.has_value();
        }
    });
    auto& events = g_layoutManager->dragController()->m_events;
    motion = events.motion.listen([] { if (press) show(candidate()); });
    ended = events.ended.listen(finish);
    render = Event::bus()->m_events.render.stage.listen(draw);
    closeWindow = Event::bus()->m_events.window.close.listen([](PHLWINDOW w) {
        if (preview && preview->window.lock() == w)
            reset();
    });
    removeMonitor = Event::bus()->m_events.monitor.preRemoved.listen([](PHLMONITOR mon) {
        if (preview && preview->monitor.lock() == mon)
            reset();
    });
}

inline void shutdown() {
    button.reset();
    motion.reset();
    ended.reset();
    render.reset();
    closeWindow.reset();
    removeMonitor.reset();
    reset();
}

} // namespace wp_snap
