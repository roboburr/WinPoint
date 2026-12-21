#pragma once

#include <algorithm>
#include <cmath>
#include <optional>

namespace wp_snap {

enum class Edge { None, Left, Right, Maximize };

// Coordinates are global logical pixels. As in titlebarBridge.js, the top edge wins at corners.
template <typename Box>
Edge edgeAt(const Box& work, double x, double y) {
    if (work.w < 2 || work.h < 1)
        return Edge::None;
    if (y <= work.y + 4)
        return Edge::Maximize;
    if (x <= work.x + 4)
        return Edge::Left;
    if (x >= work.x + work.w - 4)
        return Edge::Right;
    return Edge::None;
}

// A half is a floating window. Keep the outside edge flush if a client's minimum width
// exceeds half the work area. Never force a fixed-size client or cover another monitor.
template <typename Box>
std::optional<Box> snapFrame(Edge edge, Box work, double minW, double minH, double maxW, double maxH) {
    if (edge == Edge::None || work.w < 2 || work.h < 1 || minW > work.w || minH > work.h ||
        work.h > maxH || minW >= maxW || minH >= maxH)
        return std::nullopt;
    const double split = std::floor(work.w / 2);
    if (edge == Edge::Left)
        work.w = std::max(minW, split);
    else if (edge == Edge::Right) {
        const double width = std::max(minW, work.w - split);
        work.x += work.w - width;
        work.w = width;
    }
    if (work.w > maxW)
        return std::nullopt;
    return work;
}

} // namespace wp_snap
