// c++ -std=c++23 tests/hyprland/titlebar.cpp -o /tmp/winpoint-titlebar-test
#include "../../host/data/hyprland/acrylic-plugin/titlebar-policy.hpp"
#include <cassert>

int main() {
    using namespace wp_titlebar;
    const auto id = stripDesktop(toLower("  Org.App.DESKTOP  "));
    assert(id == "org.app");
    TitlebarPolicy p;
    assert(p.preference("app", id) == BarMode::Auto);
    p.wanted.insert(id);
    assert(p.preference("app", id) == BarMode::Always);
    p.hidden.insert("app");
    assert(p.preference("app", id) == BarMode::Never);
    p.overrides[id] = BarMode::Auto;
    assert(p.preference("app", id) == BarMode::Auto);
    p.aliases["app"] = id;
    p.overrides[id] = BarMode::Always;
    assert(p.preference("app", "") == BarMode::Always);
    p.overrides[id] = BarMode::Never;
    assert(p.preference("other", id) == BarMode::Never);
    assert(p.preference("other.app", "") == BarMode::Auto);

    assert(knownClientBar(stripDesktop(toLower("com.github.PintaProject.Pinta.desktop"))));
    assert(!knownClientBar("org.other.pinta") && !knownClientBar("google-chrome"));
    assert(needsCompositorButtons("gliff") && !needsCompositorButtons("org.other.gliff"));
    assert(overlayClass("WebcamOverlay-small", ""));
    assert(overlayClass("Hermes", "Hermes HUD") && !overlayClass("Hermes", "Home"));
    assert(!overlayClass("Other", "Hermes HUD"));

    constexpr uint32_t server = 2, client = 1;
    assert(acceptsServerFrame(server, server, 0, false));
    assert(acceptsServerFrame(server, server, server, true));
    assert(!acceptsServerFrame(server, server, client, true));
    assert(!acceptsServerFrame(server, server, 0, true));
    assert(!acceptsServerFrame(server, client, server, true));
    assert(!motifWantsTitle(1, 8) && !motifWantsTitle(2, 0));
    assert(motifWantsTitle(2, 8) && motifWantsTitle(2, 1));
    assert(!motifWantsTitle(2, 1 | 8));
}
