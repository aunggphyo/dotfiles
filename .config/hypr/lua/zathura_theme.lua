-- Run outside Hyprland. Only theme changes override a window's Ctrl+R toggle.
local config = os.getenv("XDG_CONFIG_HOME") or (os.getenv("HOME") .. "/.config")
local path = config .. "/zathura/arch-appearance"
local settings = " org.gnome.desktop.interface color-scheme"
local previous

local function apply(scheme)
  if not scheme then return end
  -- Match the desktop's dark fallback for the default preference.
  local dark = not scheme:find("prefer-light", 1, true)
  if dark == previous then return end
  local command = "set recolor " .. tostring(dark)
  local file = assert(io.open(path .. ".tmp", "w"))
  assert(file:write(command, "\n"))
  assert(file:close())
  assert(os.rename(path .. ".tmp", path))
  previous = dark

  local names = assert(io.popen("busctl --user --acquired --no-legend list"))
  for line in names:lines() do
    local pid = line:match("^org%.pwmt%.zathura%.PID%-(%d+)%s")
    if pid then
      os.execute("busctl --user --timeout=2s --quiet call org.pwmt.zathura.PID-" .. pid
        .. " /org/pwmt/zathura org.pwmt.zathura ExecuteCommand s '" .. command .. "'")
    end
  end
  names:close()
end

local monitor = assert(io.popen("gsettings monitor" .. settings))
local initial = assert(io.popen("gsettings get" .. settings))
apply(initial:read("l"))
assert(initial:close())
for line in monitor:lines() do apply(line) end
error("Zathura color-scheme monitor stopped")
