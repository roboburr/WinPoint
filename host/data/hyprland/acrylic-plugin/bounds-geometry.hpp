#pragma once

#include <algorithm>
#include <cmath>

namespace wp_bounds {

// Floating targets exclude the compositor decorations. Round inward so a
// fractional monitor edge cannot round a title bar back under a panel.
template <typename Box, typename Extents, typename Vector>
Box fit(Box box, const Box& area, const Extents& reserved, const Vector& minimum) {
    const double left   = std::ceil(area.x + std::max(0., reserved.topLeft.x));
    const double top    = std::ceil(area.y + std::max(0., reserved.topLeft.y));
    const double right  = std::floor(area.x + area.w - std::max(0., reserved.bottomRight.x));
    const double bottom = std::floor(area.y + area.h - std::max(0., reserved.bottomRight.y));
    if (box.w <= 0 || box.h <= 0 || right <= left || bottom <= top)
        return box;

    // Only shrink oversized dimensions, never past the client's minimum.
    // When the minimum cannot fit, keep the caption and its buttons reachable.
    box.w = std::min(box.w, std::max(right - left, std::ceil(minimum.x)));
    box.h = std::min(box.h, std::max(bottom - top, std::ceil(minimum.y)));
    box.x = box.w > right - left ? right - box.w : std::clamp(box.x, left, right - box.w);
    box.y = std::clamp(box.y, top, std::max(top, bottom - box.h));
    return box;
}

} // namespace wp_bounds
