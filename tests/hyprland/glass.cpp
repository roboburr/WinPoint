// c++ -std=c++23 tests/hyprland/glass.cpp -o /tmp/winpoint-glass-test
#include "../../host/data/hyprland/acrylic-plugin/window-glass.hpp"
#include <cassert>

int main() {
    using namespace std::chrono_literals;
    using namespace wp_glass;

    static_assert(appWindow("io.github.win11shell.Settings"));
    static_assert(!appWindow("com.example.Settings"));
    static_assert(!appWindow("io.github.win11shell.SecondaryTaskbar.2"));
    static_assert(!appWindow("io.github.win11shell.SecondaryDesktop.2"));
    for (auto cls : {"io.github.win11shell.Search", "io.github.win11shell.Start", "io.github.win11shell.Panel",
                     "io.github.win11shell.Flyout", "io.github.win11shell.Desktop"})
        assert(!appWindow(cls));

    static_assert(paintsPopupGlass("io.github.win11shell.Explorer"));
    static_assert(paintsPopupGlass("io.github.win11shell.FilePicker"));
    static_assert(!paintsPopupGlass("com.example.Explorer"));
    static_assert(!paintsPopupGlass("io.github.win11shell.Desktop"));
    static_assert(!paintsPopupGlass("io.github.win11shell.Calendar"));
    static_assert(!paintsPopupGlass("io.github.win11shell.Start"));
    assert(sampleMargin(.75F) == 29);
    assert(sampleMargin(1.F) == 29);
    assert(sampleMargin(1.25F) == 36);
    assert(sampleMargin(1.5F) == 43);
    assert(sampleMargin(2.F) == 56);
    for (float opacity : {0.F, .1F, .5F, .94F, 1.F}) {
        assert(5.F * strengthFor(true, opacity) == 6.25F);
        assert(strengthFor(false, opacity) == opacity);
    }
    const auto now = Clock::time_point{} + 1s;
    Focus focus;
    assert(focus.gain(false, now) == 0.F);
    assert(focus.update(true, now));
    assert(focus.gain(false, now) == 0.70F);
    assert(focus.gain(true, now) == 1.F);
    assert(focus.update(false, now + 1s));
    for (auto elapsed : {0ms, 1ms, 170ms, 340ms, 379ms}) {
        assert(!focus.update(false, now + 1s + elapsed));
        assert(focus.gain(false, now + 1s + elapsed) == 0.70F);
        assert(focus.gain(true, now + 1s + elapsed) == 1.F);
    }
    assert(focus.gain(true, now + 1380ms) == 0.F);
    // Regaining focus cancels the old expiry. A subsequent loss gets a new deadline.
    assert(focus.update(true, now + 2s));
    assert(focus.update(false, now + 2100ms));
    assert(focus.update(true, now + 2300ms));
    assert(focus.gain(false, now + 2480ms) == 0.70F);
    assert(focus.update(false, now + 2500ms));
    assert(focus.gain(true, now + 2879ms) == 1.F);
    assert(focus.gain(false, now + 2880ms) == 0.F);
}
