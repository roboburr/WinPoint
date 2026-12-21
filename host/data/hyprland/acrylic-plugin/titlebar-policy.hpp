#pragma once

#include <cctype>
#include <cstdint>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>

namespace wp_titlebar {

inline std::string toLower(std::string_view s) {
    std::string out;
    out.reserve(s.size());
    for (unsigned char c : s)
        out.push_back(static_cast<char>(std::tolower(c)));
    return out;
}

inline std::string stripDesktop(std::string_view s) {
    constexpr std::string_view suf = ".desktop";
    const auto first = s.find_first_not_of(" \t\r\n");
    if (first == std::string_view::npos)
        return {};
    s = s.substr(first, s.find_last_not_of(" \t\r\n") - first + 1);
    if (s.ends_with(suf))
        return std::string(s.substr(0, s.size() - suf.size()));
    return std::string(s);
}

enum class BarMode { Auto, Always, Never };
using Overrides = std::unordered_map<std::string, BarMode>;

struct TitlebarPolicy {
    std::unordered_set<std::string> wanted;
    std::unordered_set<std::string> hidden;
    Overrides                       overrides;
    std::unordered_map<std::string, std::string> aliases;

    BarMode preference(const std::string& cls, const std::string& init) const {
        if (overrides.empty() && hidden.empty() && wanted.empty())
            return BarMode::Auto;
        const auto alias = [this](const std::string& key) -> const std::string* {
            const auto it = aliases.find(key);
            return it == aliases.end() ? &key : &it->second;
        };
        const auto ids = {&cls, &init, alias(cls), alias(init)};
        for (const auto* id : ids)
            if (const auto it = overrides.find(*id); it != overrides.end())
                return it->second;
        for (const auto* id : ids)
            if (hidden.contains(*id)) return BarMode::Never;
        for (const auto* id : ids)
            if (wanted.contains(*id)) return BarMode::Always;
        return BarMode::Auto;
    }
};

// These apps put controls in their main toolbar even with a compositor that
// advertises server decorations. Their desktop IDs are matched exactly.
inline bool knownClientBar(std::string_view id) {
    return id == "com.github.pintaproject.pinta" || id == "pinta" ||
           id == "org.gnome.papers" || id == "org.gnome.papers-previewer" ||
           id == "org.gnome.diskutility" || id == "gnome-disks" ||
           id == "org.gnome.calculator" || id == "gnome-calculator";
}

// Omarchy's Gliff 0.5.0 explicitly clears its Adw.HeaderBar button
// layout (crates/gliff/src/main.rs) and leaves closing to the WM.
inline bool needsCompositorButtons(std::string_view id) {
    return id == "gliff";
}

inline bool overlayClass(std::string_view cls, std::string_view title) {
    // Omasnap 1.27 explicitly uses frameless capture and pinned overlays.
    return cls == "omasnap" || cls == "WebcamOverlay-small" || cls == "WebcamOverlay-medium" || cls == "WebcamOverlay-large" ||
           (cls == "Hermes" && title == "Hermes HUD");
}

// XDG unset_mode clears the preference. In the KDE protocol an explicit
// request_mode(0) instead means "no decoration".
inline bool acceptsServerFrame(uint32_t serverMode, uint32_t sent, uint32_t requested, bool hasRequest) {
    return sent == serverMode && (!hasRequest || requested == serverMode);
}

inline bool motifWantsTitle(uint32_t flags, uint32_t decorations) {
    // In the presence of MWM_DECOR_ALL the remaining bits are exclusions.
    constexpr uint32_t hintsDecorations = 1u << 1, all = 1u, title = 1u << 3;
    return (flags & hintsDecorations) && (bool(decorations & all) != bool(decorations & title));
}

} // namespace wp_titlebar
