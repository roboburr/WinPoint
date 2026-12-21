-- Minimal nested Hyprland for testing winpoint-acrylic.so without touching the real session.
hl.config({
  decoration = {
    rounding = 8,
    blur = { enabled = true, variant = 0, size = 14, passes = 4, noise = 0.0, vibrancy = 0.0, contrast = 1.0, brightness = 1.0 },
  },
  misc = { disable_hyprland_logo = true, disable_splash_rendering = true },
})
hl.window_rule({ match = { class = ".*" }, opacity = "0.55 0.55", float = true })

