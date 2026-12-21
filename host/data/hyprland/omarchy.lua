-- WinPoint rules and exact Acrylic Liquid Glass base for Hyprland 0.57+ Lua (Omarchy 4.6.1+).
-- Applied live by ~/.local/bin/winpoint-hyprland --on, or load from ~/.config/hypr/hyprland.lua via dofile().
-- When ~/.local/lib/winpoint/winpoint-acrylic.so is loaded, Hyprland runs a clean Dual Kawase blur base
-- and the plugin applies the exact shader from extension/frostedBridge.js (bevel, 9-tap smoothing,
-- 1.28 saturation, +0.025 rim, 0.038 grain).
hl.config({
  binds = {
    drag_center_window = false,
  },
  -- Pointer hover must not move keyboard focus or the active window's glass.
  input = {
    follow_mouse = 2,
    float_switch_override_focus = 0,
  },
  misc = {
    mouse_move_focuses_monitor = false,
  },
  general = {
    resize_on_border = true,
    extend_border_grab_area = 10,
    hover_icon_on_border = true,
  },
  decoration = {
    rounding = 2,
    blur = {
      enabled = true,
      variant = 0, -- Pure Dual Kawase base; winpoint-acrylic.so runs the exact frostedBridge.js finish
      size = 5,
      passes = 2,
      new_optimizations = true,
      xray = false,
      contrast = 1.0,
      brightness = 1.0,
      noise = 0.0,
      vibrancy = 0.0,
      vibrancy_darkness = 0.0,
      ignore_opacity = true,
      popups = true,
      popups_ignorealpha = 0.05,
    },
  },
})

-- Native gtk4-layer-shell surfaces (taskbar, Start, flyouts, desktop).
-- Only win11-start animates at the compositor level so its whole rounded card and glass move together,
-- matching Ubuntu/GNOME WinPoint (extension/frostedBridge.js: 220 ms rise, 167 ms drop + fade).
hl.layer_rule({
  match = { namespace = "^win11-(panel|panel-strip|flyout)$" },
  blur = true,
  blur_popups = true,
  ignore_alpha = 0.05,
  no_anim = true,
})
hl.layer_rule({
  match = { namespace = "^win11-start$" },
  blur = true,
  blur_popups = true,
  ignore_alpha = 0.05,
  no_anim = false,
})
hl.layer_rule({
  match = { namespace = "^win11-desktop$" },
  blur = false,
  blur_popups = true,
  ignore_alpha = 0.05,
  no_anim = true,
})

-- Curves match extension/frostedBridge.js (open: 220 ms ease-out cubic, opacity 1.0; close: 167 ms ease-in cubic + fade).
-- winpoint-acrylic.so overrides Start's travel distance to exactly 12 logical px via layer.opened / layer.closed.
hl.curve("w11StartRise", { type = "bezier", points = { { 0.215, 0.61 }, { 0.355, 1.0 } } })
hl.curve("w11StartDrop", { type = "bezier", points = { { 0.64, 0.0 }, { 0.78, 0.0 } } })
hl.animation({ leaf = "layersIn", enabled = true, speed = 2.2, bezier = "w11StartRise", style = "fade" })
hl.animation({ leaf = "layersOut", enabled = true, speed = 1.67, bezier = "w11StartDrop", style = "fade" })
hl.animation({ leaf = "fadeLayersIn", enabled = true, speed = 0.01, bezier = "w11StartRise" })
hl.animation({ leaf = "fadeLayersOut", enabled = true, speed = 1.67, bezier = "w11StartDrop" })

-- Close Start and open flyouts (Quick Settings, Notifications, etc.) immediately when clicking outside them
-- (another window, or desktop fallback) or opening/focusing another window.
-- Taskbar clicks (Start, Search, empty strip, tray, apps, clock, system) and desktop clicks are handled directly
-- by win11-shell. Uses dismiss-only actions with zero timer delay so nothing ever double-toggles.
local function find_layer(ns)
  for _, l in ipairs(hl.get_layers()) do
    if l.namespace == ns then
      return l
    end
  end
  return nil
end
local function on_taskbar(p)
  for _, l in ipairs(hl.get_layers()) do
    if (l.namespace == "win11-panel" or l.namespace == "win11-panel-strip")
      and p.x >= l.x and p.x <= l.x + l.w
      and p.y >= l.y + l.h - 48 and p.y <= l.y + l.h then
      return true
    end
  end
  return false
end
local function read_flyout_rects()
  local xdg = os.getenv("XDG_RUNTIME_DIR")
  if not xdg or xdg == "" then return {} end
  local f = io.open(xdg .. "/win11-gnome/flyout-rects.txt", "r")
  if not f then return {} end
  local rects = {}
  for line in f:lines() do
    local x, y, w, h = line:match("^%s*(-?%d+)%s+(-?%d+)%s+(%d+)%s+(%d+)")
    if x then
      rects[#rects + 1] = { x = tonumber(x), y = tonumber(y), w = tonumber(w), h = tonumber(h) }
    end
  end
  f:close()
  return rects
end
local function in_any_rect(p, rects, origin)
  local ox = origin and origin.x or 0
  local oy = origin and origin.y or 0
  for _, r in ipairs(rects) do
    local x0 = ox + r.x
    local y0 = oy + r.y
    if p.x >= x0 and p.x <= x0 + r.w and p.y >= y0 and p.y <= y0 + r.h then
      return true
    end
  end
  return false
end
local function close_start_now()
  if not find_layer("win11-start") then return end
  hl.exec_cmd("gdbus call --session --dest io.github.win11shell.Start --object-path /io/github/win11shell/Start --method org.gtk.Actions.Activate start-close '[]' '{}'")
end
local function close_flyout_now()
  local rects = read_flyout_rects()
  if #rects == 0 then return end
  hl.exec_cmd("gdbus call --session --dest io.github.win11shell.Panel --object-path /io/github/win11shell/Panel --method org.gtk.Actions.Activate panel-dismiss-flyout '[]' '{}'")
end
local function on_app_window(p)
  if not hl.get_windows then return false end
  for _, w in ipairs(hl.get_windows()) do
    if w.mapped and w.visible and w.at and w.size then
      local cls = tostring(w.class or "")
      if not cls:match("^io%.github%.win11shell%.(Desktop|Panel)") then
        -- Include 32 px above the window for WinPoint custom titlebars.
        if p.x >= w.at.x and p.x <= w.at.x + w.size.x
          and p.y >= w.at.y - 32 and p.y <= w.at.y + w.size.y then
          return true
        end
      end
    end
  end
  return false
end
_G.winpoint_dismiss_start_outside = function()
  local p = hl.get_cursor_pos()
  if not p then return end
  if on_taskbar(p) or not on_app_window(p) then
    return
  end
  local s = find_layer("win11-start")
  if s and not (p.x >= s.x and p.x <= s.x + s.w and p.y >= s.y and p.y <= s.y + s.h) then
    hl.exec_cmd("gdbus call --session --dest io.github.win11shell.Start --object-path /io/github/win11shell/Start --method org.gtk.Actions.Activate start-close '[]' '{}'")
  end
  local rects = read_flyout_rects()
  if #rects > 0 and not in_any_rect(p, rects, find_layer("win11-panel")) then
    hl.exec_cmd("gdbus call --session --dest io.github.win11shell.Panel --object-path /io/github/win11shell/Panel --method org.gtk.Actions.Activate panel-dismiss-flyout '[]' '{}'")
  end
end
_G.winpoint_start_event_subs = {
  hl.on("window.open", function(w)
    if w then
      close_start_now()
      close_flyout_now()
    end
  end),
  hl.on("window.active", function(w)
    if w then
      close_start_now()
      close_flyout_now()
    end
  end),
  hl.on("workspace.active", function()
    close_start_now()
    close_flyout_now()
  end),
}
if not _G.winpoint_start_dismiss_bound then
  _G.winpoint_start_dismiss_bound = true
  local function dispatch()
    if _G.winpoint_dismiss_start_outside then
      _G.winpoint_dismiss_start_outside()
    end
  end
  hl.bind("mouse:272", dispatch, { click = true, non_consuming = true, description = "Sluit Start bij klik buiten Start" })
  hl.bind("mouse:273", dispatch, { click = true, non_consuming = true, description = "Sluit Start bij rechtsklik buiten Start" })
end

-- WinPoint supplies the default title bars when its plug-in is loaded. Keep Omarchy's
-- existing external-app decorations as a fallback if building or loading the plug-in failed.
local hyprbars = hl.plugin and hl.plugin.hyprbars
local winpoint_acrylic_loaded = false
local ok, plugins = pcall(hl.get_loaded_plugins)
if ok and type(plugins) == "table" then
  for _, plugin in pairs(plugins) do
    if plugin.name == "winpoint-acrylic" then winpoint_acrylic_loaded = true; break end
  end
end
if hyprbars and winpoint_acrylic_loaded then
  hl.config({
    plugin = {
      hyprbars = {
        enabled = false,
      },
    },
  })
  hl.window_rule({
    match = { class = ".*" },
    tag = "-omarchy-titlebar",
    ["hyprbars:no_bar"] = true,
  })
end

-- Native WinPoint applications draw their own title bar, caption buttons, and resize edges
local native = {
  match = { class = "^io\\.github\\.win11shell\\..*" },
  tag = "-omarchy-titlebar",
  border_size = 0,
  rounding = 2,
  no_blur = false,
  no_shadow = false,
  focus_on_activate = true,
}
if hyprbars then
  native["hyprbars:no_bar"] = true
end
hl.window_rule(native)
-- GTK sets w11-square for maximized, fullscreen and tiled windows.
hl.window_rule({ match = { class = native.match.class, fullscreen = true }, rounding = 0 })
hl.window_rule({ match = { class = native.match.class, float = false }, rounding = 0 })

-- Fallback window rules when gtk4-layer-shell is unavailable
hl.window_rule({
  match = { class = "^io\\.github\\.win11shell\\.(Panel|SecondaryTaskbar\\.Monitor\\d+|Start|Flyout|Desktop|SecondaryDesktop\\.Monitor\\d+)$" },
  float = true,
  pin = true,
  border_size = 0,
  no_shadow = true,
})

-- Layer surfaces and their popups use the GTK alpha mask above. Ordinary
-- fallback windows instead need the same outer radii as their GTK frames.
hl.window_rule({ match = { class = "^io\\.github\\.win11shell\\.(Start|Flyout)$" }, rounding = 8 })
hl.window_rule({ match = { class = "^io\\.github\\.win11shell\\.(Panel|SecondaryTaskbar\\.Monitor\\d+|Desktop|SecondaryDesktop\\.Monitor\\d+)$" }, rounding = 0 })
