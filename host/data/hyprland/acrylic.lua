-- Both session.lua and the live launcher come through this gate. A config load
-- registers a path now, then Hyprland initializes it AFTER parsing the config.
local mode, ticket = ...
local cfg = "@WINPOINT_CONFIG@"
local plugin = "@ACRYLIC_PLUGIN@"
local loading = cfg .. "/acrylic-loading"
local disabled = cfg .. "/acrylic-disabled"
local instance = os.getenv("HYPRLAND_INSTANCE_SIGNATURE")

local function read(path)
  local f = io.open(path, "r")
  if not f then return nil end
  local value = f:read("l")
  f:close()
  return value or ""
end

-- Don't mark an attempt while running Hyprland --verify-config inside a session.
if not instance or instance == "" or (read("/proc/self/cmdline") or ""):find("--verify-config", 1, true) then return end

local function loaded()
  local ok, plugins = pcall(hl.get_loaded_plugins)
  if not ok or type(plugins) ~= "table" then return nil end
  for _, p in pairs(plugins) do
    if p.name == "winpoint-acrylic" then return true end
  end
  return false
end

local function write(path, text)
  os.remove(path .. ".tmp")
  local f = io.open(path .. ".tmp", "w")
  if not f then return false end
  local written = f:write(text, "\n")
  local closed = f:close()
  return written and closed and os.rename(path .. ".tmp", path)
end

local pid = (read("/proc/self/stat") or ""):match("^(%d+) ")
local function repair()
  if not hl.timer or not pid then return end
  -- Start outside parsing, once the normal desktop is usable. The helper serializes
  -- builds, permits one attempt per compositor and never loads code into this process.
  hl.timer(function()
    if not read(cfg .. "/acrylic-safe-mode") and (read(disabled) or ""):match("^auto ") then
      hl.exec_cmd("@REBUILD_COMMAND@" .. pid)
    end
  end, { timeout = 2000, type = "oneshot" })
end

local function disable(reason)
  if write(disabled, "auto " .. reason) then
    os.remove(loading)
    repair()
  else
    pcall(hl.exec_cmd, "notify-send -a WinPoint 'WinPoint safe mode' 'Cannot save plugin state. Check folder permissions.'")
  end
end

local function register()
  if not hl.plugin or not hl.plugin.load then return false end
  local ok, result = pcall(hl.plugin.load, plugin)
  return ok and result ~= false
end

local previous = read(loading)
local blocked = read(disabled)
local present = loaded()
local owner = instance .. (mode and ":live:" .. ticket or ":config")

-- Plugin initialization triggers recursive config reloads. A successful load
-- must be re-registered or Hyprland will unload it. Keep the crash marker until
-- the plugin has remained visible through the first seconds of the event loop.
local function verify(attempt)
  hl.timer(function()
    if read(loading) ~= attempt then return end
    if loaded() then
      os.remove(loading)
    elseif not read(disabled) then
      disable("Hyprland did not activate Acrylic. Check the Hyprland log.")
    end
  end, { timeout = 3000, type = "oneshot" })
end

if present then
  if not mode then register() end
  if previous then verify(previous) end
  return
end
if read(cfg .. "/acrylic-safe-mode") then return end
if blocked then
  if blocked:match("^auto ") then return repair() end
  -- A retry requested in the current session waits for the next sign-in.
  if not blocked:match("^retry ") or blocked == "retry " .. instance then return end
  if not os.remove(disabled) then return end
end
if previous then
  if previous:sub(1, #instance + 1) ~= instance .. ":" then
    disable("The previous Acrylic startup was interrupted.")
  elseif mode == "verify" and previous == owner then
    disable("Hyprland rejected Acrylic. Check the Hyprland log.")
  elseif not mode then
    -- A reload before completion must never start a second attempt.
    verify(previous)
  end
  return
end
if mode == "verify" then return end
if present == nil or not hl.timer then
  return disable("Hyprland cannot verify the Acrylic plugin.")
end

local fingerprint = read(cfg .. "/acrylic.sha256")
if fingerprint and fingerprint:match("^unavailable ") then return disable("Acrylic was unavailable during installation.") end
local expected, binary = (fingerprint or ""):match("^(%x+) (%x+)$")
if not binary or #expected ~= 64 or #binary ~= 64 then
  return disable("Missing Acrylic fingerprint.")
end
-- Hash the running compositor, even after pacman has replaced /usr/bin/Hyprland.
-- The sha256sum child cannot use /proc/self/exe (that would hash itself).
local function hashes()
  local quoted = "'" .. plugin:gsub("'", "'\\''") .. "'"
  local pipe = assert(io.popen("/usr/bin/sha256sum -- /proc/" .. pid .. "/exe " .. quoted .. " 2>/dev/null"))
  local first, second = pipe:read("l"), pipe:read("l")
  pipe:close()
  return (first or ""):match("^(%x+) "), (second or ""):match("^\\?(%x+) ")
end
local ok, current, installed = pcall(hashes)
if not ok or not current then
  return disable("Could not verify the running Hyprland executable.")
elseif current ~= expected then
  return disable("Hyprland has changed since Acrylic was installed.")
elseif installed ~= binary then
  return disable("The Acrylic plugin is missing or has changed.")
end
if not write(loading, owner) then
  return disable("Cannot save the Acrylic startup marker.")
end
if mode == "live" then return end -- the launcher loads synchronously via hyprctl
if not register() then return disable("Hyprland refused to register Acrylic.") end
verify(owner)
