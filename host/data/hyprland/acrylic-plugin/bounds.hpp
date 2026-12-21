// Floating windows use client boxes in global logical coordinates.
#pragma once

#include <algorithm>
#include "bounds-geometry.hpp"
#include <desktop/view/window/Window.hpp>
#include <layout/LayoutManager.hpp>
#include <layout/supplementary/DragController.hpp>
#include <managers/fullscreen/FullscreenController.hpp>
#include <output/Monitor.hpp>

namespace wp_bounds {

inline CBox workArea(PHLMONITOR monitor) {
    return monitor ? monitor->logicalBoxMinusReserved() : CBox{};
}

inline void fitOnOpen(PHLWINDOW w, double titleHeight) {
    if (!w || !w->mapped() || w->isHidden())
        return;
    const auto target = w->layoutTarget();
    const auto monitor = w->m_monitor.lock();
    if (!monitor || !target || target->type() != Layout::TARGET_TYPE_WINDOW || !target->floating() ||
        g_layoutManager->dragController()->target() == target)
        return;
    const auto traits = w->backend().traits();
    const auto modes = Fullscreen::controller()->getFullscreenModes(w);
    if (traits.overrideRedirect || traits.preventsFocus || !traits.wantsFocus ||
        modes.internal != Fullscreen::FSMODE_NONE || modes.client != Fullscreen::FSMODE_NONE)
        return;
    auto reserved = w->getFullWindowReservedArea();
    // A just-added sticky bar may not yet be in the positioner's cached area.
    reserved.topLeft.y = std::max(reserved.topLeft.y, titleHeight);
    const auto original = target->position();
    const auto adjusted = fit(original, workArea(monitor), reserved, target->minSize().value_or(Vector2D{}));
    if (adjusted != original)
        target->setPositionGlobal(adjusted);
}

} // namespace wp_bounds
