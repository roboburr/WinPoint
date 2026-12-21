-- WinPoint session for Hyprland 0.57+ (Lua).
-- Loaded instead of Omarchy's desktop layer when ~/.config/winpoint/session exists (see the switch at the top of
-- ~/.config/hypr/hyprland.lua). Keeps only Omarchy's hardware layer (environment, keyboard, monitors, GPU) and
-- drops its shell, title bars, tiling binds and window rules, so WinPoint behaves like a Windows desktop:
-- floating windows, real maximize and minimize, Windows shortcuts and WinPoint title bars.
local home = os.getenv("HOME")
local bin = "@BIN_DIR@"
local cfg = home .. "/.config/winpoint"
local omarchy = os.getenv("OMARCHY_PATH") or "/usr/share/omarchy"

local function exists(path)
  local f = io.open(path, "r")
  if f then f:close() end
  return f ~= nil
end

-- Omarchy's hardware layer, when Omarchy is installed. Nothing here starts its shell or adds its binds.
if exists(omarchy .. "/default/hypr/bootstrap.lua") then
  dofile(omarchy .. "/default/hypr/bootstrap.lua")
  require("default.hypr.helpers")
  require("default.hypr.wide-gamut")
  require("default.hypr.monitors")
  require("default.hypr.envs")
  require("default.hypr.input")
  -- The user's own monitor and input overrides stay in charge.
  pcall(require, "hypr.monitors")
  pcall(require, "hypr.input")
else
  hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })
  hl.env("XDG_CURRENT_DESKTOP", "Hyprland")
  hl.env("XDG_SESSION_TYPE", "wayland")
  hl.env("GDK_BACKEND", "wayland,x11,*")
  hl.env("QT_QPA_PLATFORM", "wayland;xcb")
end

-- WinPoint's rules and Acrylic Liquid Glass base (shared with the live switch on Omarchy).
local acrylic_plugin = bin:gsub("/bin$", "") .. "/lib/winpoint/winpoint-acrylic.so"
if exists(acrylic_plugin) and hl.plugin and hl.plugin.load then
  pcall(hl.plugin.load, acrylic_plugin)
end
if exists(cfg .. "/omarchy.lua") then
  dofile(cfg .. "/omarchy.lua")
end

-- A Windows desktop: every window floats, no gaps, no compositor borders, a soft shadow.
hl.config({
  general = {
    layout = "dwindle",
    gaps_in = 0,
    gaps_out = 0,
    border_size = 0,
    resize_on_border = true,
    extend_border_grab_area = 10,
    hover_icon_on_border = true,
  },
  decoration = {
    shadow = {
      enabled = true,
      range = 24,
      render_power = 3,
      color = "rgba(00000059)",
      color_inactive = "rgba(00000033)",
    },
  },
  misc = {
    disable_hyprland_logo = true,
    disable_splash_rendering = true,
    focus_on_activate = true,
  },
  ecosystem = {
    no_update_news = true,
    no_donation_nag = true,
  },
  animations = { enabled = true },
})
hl.curve("w11", { type = "bezier", points = { { 0.1, 0.9 }, { 0.2, 1.0 } } })
hl.animation({ leaf = "windowsIn", enabled = true, speed = 2.5, bezier = "w11", style = "popin 92%" })
hl.animation({ leaf = "windowsOut", enabled = true, speed = 1.6, bezier = "w11", style = "popin 92%" })
hl.animation({ leaf = "windowsMove", enabled = true, speed = 2.5, bezier = "w11" })
hl.animation({ leaf = "fade", enabled = true, speed = 2.5, bezier = "w11" })
hl.animation({ leaf = "workspaces", enabled = true, speed = 3, bezier = "w11", style = "slide" })

hl.window_rule({ match = { class = ".*" }, float = true })

-- ---- Windows shortcuts --------------------------------------------------------------------------------
local function bridge(method, args)
  local json = args or "{}"
  return "busctl --user call io.github.win11shell.GnomeBridge /io/github/win11shell/GnomeBridge "
    .. "io.github.win11shell.GnomeBridge Call ss " .. method .. " '" .. json .. "'"
end

local function on_active(method, extra)
  return function()
    local w = hl.get_active_window()
    if not w or not w.address or not tostring(w.address):match("^0x%x+$") then return end
    local json = '{"id":"' .. w.address .. '"' .. (extra or "") .. "}"
    hl.exec_cmd(bridge(method, json))
  end
end

local function action(object, name)
  return "gdbus call --session --dest io.github.win11shell." .. object .. " --object-path /io/github/win11shell/" .. object
    .. " --method org.gtk.Actions.Activate " .. name .. " '[]' '{}'"
end

hl.bind("Super_L", hl.dsp.exec_cmd(action("Start", "start-toggle")), { release = true, description = "Start" })
hl.bind("SUPER + E", hl.dsp.exec_cmd(bin .. "/win11-explorer"), { description = "Verkenner" })
hl.bind("SUPER + I", hl.dsp.exec_cmd(bin .. "/win11-app --app settings"), { description = "Instellingen" })
hl.bind("SUPER + S", hl.dsp.exec_cmd(action("Panel", "panel-search")), { description = "Zoeken" })
hl.bind("SUPER + TAB", hl.dsp.exec_cmd(action("Panel", "panel-taskview")), { description = "Taakweergave" })
hl.bind("SUPER + D", hl.dsp.exec_cmd(bridge("windows.showDesktop")), { description = "Bureaublad" })
hl.bind("CTRL + SHIFT + ESCAPE", hl.dsp.exec_cmd(bin .. "/win11-app --app taskmgr"), { description = "Taakbeheer" })
hl.bind("CTRL + ALT + T", hl.dsp.exec_cmd("xdg-terminal-exec"), { description = "Terminal" })

hl.bind("ALT + F4", hl.dsp.window.close(), { description = "Venster sluiten" })
hl.bind("ALT + TAB", hl.dsp.window.cycle_next(), { description = "Volgend venster" })
hl.bind("SUPER + UP", hl.dsp.window.fullscreen({ mode = "maximized", action = "set" }), { description = "Maximaliseren" })
hl.bind("SUPER + DOWN", function()
  local w = hl.get_active_window()
  if not w then return end
  if w.fullscreen and w.fullscreen ~= 0 then
    hl.dispatch(hl.dsp.window.fullscreen({ mode = "maximized", action = "unset" }))
  else
    on_active("windows.minimize")()
  end
end, { description = "Vorige grootte of minimaliseren" })
hl.bind("SUPER + LEFT", on_active("windows.snap", ',"edge":"left"'), { description = "Links vastzetten" })
hl.bind("SUPER + RIGHT", on_active("windows.snap", ',"edge":"right"'), { description = "Rechts vastzetten" })
hl.bind("SUPER + CTRL + LEFT", hl.dsp.focus({ workspace = "m-1" }), { description = "Vorig bureaublad" })
hl.bind("SUPER + CTRL + RIGHT", hl.dsp.focus({ workspace = "m+1" }), { description = "Volgend bureaublad" })

hl.bind("SUPER + mouse:272", hl.dsp.window.drag(), { mouse = true, description = "Venster verplaatsen" })
hl.bind("SUPER + mouse:273", hl.dsp.window.resize(), { mouse = true, description = "Venster vergroten of verkleinen" })

local snip = "sh -c 'grim -g \"$(slurp)\" - | wl-copy'"
hl.bind("Print", hl.dsp.exec_cmd(snip), { description = "Schermopname" })
hl.bind("SUPER + SHIFT + S", hl.dsp.exec_cmd(snip), { description = "Knipprogramma" })

hl.bind("XF86AudioRaiseVolume", hl.dsp.exec_cmd("wpctl set-volume -l 1.0 @DEFAULT_AUDIO_SINK@ 5%+"), { locked = true, repeating = true })
hl.bind("XF86AudioLowerVolume", hl.dsp.exec_cmd("wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-"), { locked = true, repeating = true })
hl.bind("XF86AudioMute", hl.dsp.exec_cmd("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle"), { locked = true })
hl.bind("XF86AudioMicMute", hl.dsp.exec_cmd("wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle"), { locked = true })
hl.bind("XF86MonBrightnessUp", hl.dsp.exec_cmd("brightnessctl set 5%+"), { locked = true, repeating = true })
hl.bind("XF86MonBrightnessDown", hl.dsp.exec_cmd("brightnessctl set 5%-"), { locked = true, repeating = true })
hl.bind("XF86AudioPlay", hl.dsp.exec_cmd("playerctl play-pause"), { locked = true })
hl.bind("XF86AudioNext", hl.dsp.exec_cmd("playerctl next"), { locked = true })
hl.bind("XF86AudioPrev", hl.dsp.exec_cmd("playerctl previous"), { locked = true })

-- ---- Start ------------------------------------------------------------------------------------------
hl.on("hyprland.start", function()
  hl.exec_cmd("dbus-update-activation-environment --systemd --all")
  hl.exec_cmd(bin .. "/winpoint-hyprland --on")
end)

