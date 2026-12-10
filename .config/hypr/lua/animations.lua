-- ==================================================
--  KoolDots (2026)
--  Project URL: https://github.com/LinuxBeginnings
--  License: GNU GPLv3
--  SPDX-License-Identifier: GPL-3.0-or-later
-- ==================================================

-- Converted from config/hypr/user_configs/UserAnimations.conf.

local configHome = os.getenv("XDG_CONFIG_HOME") or ((os.getenv("HOME") or "") .. "/.config")
local user_anim = configHome .. "/hypr/user_configs/user_animations.lua"

local function has_active_lua_content(path)
  local handle = io.open(path, "r")
  if not handle then
    return false
  end
  for line in handle:lines() do
    local trimmed = line:match("^%s*(.-)%s*$")
    if trimmed ~= "" and not trimmed:match("^%-%-") then
      handle:close()
      return true
    end
  end
  handle:close()
  return false
end

-- If user_animations.lua contains active animation configuration,
-- skip default animations so preset definitions (like windows or workspaces) are not overridden by default child leaves.
if has_active_lua_content(user_anim) then
  return
end

hl.config({
    animations = {
        enabled = true,
    },
})

hl.curve("motionEnter", { type = "bezier", points = { { 0.18, 0.8 }, { 0.3, 1 } } })
hl.curve("motionExit", { type = "bezier", points = { { 0.4, 0 }, { 0.85, 0.6 } } })
hl.curve("motionMove", { type = "bezier", points = { { 0.3, 0 }, { 0.2, 1 } } })

hl.animation({ leaf = "windows", enabled = true, speed = 2.4, bezier = "motionEnter", style = "popin 94%" })
hl.animation({ leaf = "windowsOut", enabled = true, speed = 1.6, bezier = "motionExit", style = "popin 96%" })
hl.animation({ leaf = "windowsMove", enabled = true, speed = 2.2, bezier = "motionMove" })

hl.animation({ leaf = "workspaces", enabled = true, speed = 2.7, bezier = "motionMove", style = "slidefade 24%" })
hl.animation({ leaf = "specialWorkspace", enabled = true, speed = 2.2, bezier = "motionEnter", style = "fade" })

hl.animation({ leaf = "fade", enabled = true, speed = 1.7, bezier = "motionEnter" })
hl.animation({ leaf = "fadeIn", enabled = true, speed = 2.4, bezier = "motionEnter" })
hl.animation({ leaf = "fadeOut", enabled = true, speed = 1.6, bezier = "motionExit" })
hl.animation({ leaf = "fadePopupsIn", enabled = true, speed = 1.5, bezier = "motionEnter" })
hl.animation({ leaf = "fadePopupsOut", enabled = true, speed = 1.1, bezier = "motionExit" })

hl.animation({ leaf = "border", enabled = true, speed = 1.6, bezier = "motionEnter" })
hl.animation({ leaf = "borderangle", enabled = false })
