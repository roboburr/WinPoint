// Standalone geometry regression. Build with c++ -std=c++23 tests/hyprland/snap.cpp -o /tmp/winpoint-snap-test
#include "../../host/data/hyprland/acrylic-plugin/snap-geometry.hpp"
#include <cassert>

struct Box {
    double x, y, w, h;
    bool operator==(const Box&) const = default;
};

int main() {
    using namespace wp_snap;
    // Secondary output to the left, top panel 24 px and a 48 px taskbar.
    constexpr Box work{-1441, 24, 1441, 828};
    assert(edgeAt(work, -1441, 0) == Edge::Maximize);
    assert(edgeAt(work, -1, 28) == Edge::Maximize);
    assert(edgeAt(work, -1437, 29) == Edge::Left);
    assert(edgeAt(work, -4, 29) == Edge::Right);
    assert(edgeAt(work, -5, 600) == Edge::None);
    assert(edgeAt(work, -750, 899) == Edge::None);
    assert(edgeAt(work, -1436, 40) == Edge::None);

    const auto left = snapFrame(Edge::Left, work, 1, 1, INFINITY, INFINITY);
    const auto right = snapFrame(Edge::Right, work, 1, 1, INFINITY, INFINITY);
    assert((left == Box{-1441, 24, 720, 828}));
    assert((right == Box{-721, 24, 721, 828}));
    assert(snapFrame(Edge::Maximize, work, 1, 1, INFINITY, INFINITY) == work);
    assert(!snapFrame(Edge::None, work, 1, 1, INFINITY, INFINITY));
    assert((snapFrame(Edge::Right, work, 800, 1, INFINITY, INFINITY) == Box{-800, 24, 800, 828}));
    assert(!snapFrame(Edge::Left, work, 400, 200, 400, 200));
    assert(!snapFrame(Edge::Left, work, 1, 797 + 32, INFINITY, INFINITY));
    assert(!snapFrame(Edge::Maximize, work, 1, 1, 1440, INFINITY));
    assert(!snapFrame(Edge::Right, work, 1, 1, 720, INFINITY));
    assert(!snapFrame(Edge::Left, work, 1442, 1, INFINITY, INFINITY));
}
