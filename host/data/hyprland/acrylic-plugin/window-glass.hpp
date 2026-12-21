#pragma once

#include <algorithm>
#include <chrono>
#include <cmath>
#include <string_view>

namespace wp_glass {

using Clock = std::chrono::steady_clock;
constexpr auto kHold = std::chrono::milliseconds(380);
constexpr float kStrength = 1.25F;

// Hyprland normally supplies the window alpha as the blur strength. Keep
// compositor opacity rules out of the radius of a WinPoint app's backdrop.
constexpr float strengthFor(bool app, float incoming) {
    return app ? kStrength : incoming;
}

// The outermost shader tap is 12.5 logical pixels from the refracted
// centre, which shifts by up to 15. Include linear filtering and round out.
inline int sampleMargin(float scale) {
    return static_cast<int>(std::ceil(27.5F * std::max(1.F, scale))) + 1;
}

// Only these native-kit clients paint their own cached, rounded backdrop
// for menu popovers. Shell surfaces and Calendar still need compositor blur.
constexpr bool paintsPopupGlass(std::string_view cls) {
    constexpr std::string_view prefix = "io.github.win11shell.";
    if (!cls.starts_with(prefix))
        return false;
    cls.remove_prefix(prefix.size());
    return cls == "Explorer" || cls == "FilePicker" || cls == "Settings" || cls == "TaskManager" ||
           cls == "Search" || cls == "Disks" || cls == "DefaultApps" || cls == "Installer";
}

constexpr bool appWindow(std::string_view cls) {
    return cls.starts_with("io.github.win11shell.") &&
           cls != "io.github.win11shell.Search" &&
           cls != "io.github.win11shell.Start" &&
           cls != "io.github.win11shell.Panel" &&
           cls != "io.github.win11shell.Flyout" &&
           cls != "io.github.win11shell.Desktop" &&
           !cls.starts_with("io.github.win11shell.SecondaryTaskbar") &&
           !cls.starts_with("io.github.win11shell.SecondaryDesktop");
}

// GTK crossfades its opaque background and translucent tint in 340 ms. The
// backdrop must be complete before the first translucent frame and remain
// unchanged until the last one, even if focus reverses during the transition.
struct Focus {
    bool active = false;
    Clock::time_point until{};

    bool update(bool focused, Clock::time_point now) {
        if (active == focused)
            return false;
        active = focused;
        until = active ? Clock::time_point{} : now + kHold;
        return true;
    }

    float gain(bool light, Clock::time_point now) const {
        if (!active && now >= until)
            return 0.F;
        return light ? 1.F : 0.70F;
    }
};

} // namespace wp_glass
