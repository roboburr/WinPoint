// c++ -std=c++23 tests/hyprland/bounds.cpp -o /tmp/winpoint-bounds-test
#include "../../host/data/hyprland/acrylic-plugin/bounds-geometry.hpp"
#include <cassert>

struct Box {
    double x, y, w, h;
    bool operator==(const Box&) const = default;
};
struct Point { double x, y; };
struct Extents { Point topLeft, bottomRight; };

int main() {
    using wp_bounds::fit;
    // Both origins can be negative. The work area already excludes the panels.
    constexpr Box left{-1920, -1070, 1920, 991}, right{2560, 38, 1280, 662};
    constexpr Extents native{}, injected{{0, 32}, {}}, border{{3, 34}, {3, 5}};
    constexpr Box huge{-2210, -1432, 3000, 2400};
    constexpr Point none{};
    assert(fit(huge, left, native, none) == left);
    assert((fit(huge, left, injected, none) == Box{-1920, -1038, 1920, 959}));
    // A hard minimum keeps the upper-right controls reachable even when
    // the left and bottom edges physically cannot fit on the screen.
    const auto fixed = fit(huge, left, injected, Point{2450, 1170});
    assert((fixed == Box{-2450, -1038, 2450, 1170}));
    assert(fit(fixed, left, injected, Point{2450, 1170}) == fixed);
    assert((fit(Box{2700, -330, 600, 1500}, right, native, none) == Box{2700, 38, 600, 662}));
    assert((fit(Box{3670, 580, 600, 500}, right, border, none) == Box{3237, 195, 600, 500}));
    assert((fit(huge, Box{-800.5, 20.25, 800.5, 600.5}, injected, none) == Box{-800, 53, 800, 567}));
    constexpr Box ok{2700, 65, 600, 360};
    assert(fit(ok, right, native, none) == ok);
    assert(fit(ok, Box{}, injected, none) == ok);
}
