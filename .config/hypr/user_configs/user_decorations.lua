-- ==================================================
--  KoolDots (2026)
--  Project URL: https://github.com/LinuxBeginnings
--  License: GNU GPLv3
--  SPDX-License-Identifier: GPL-3.0-or-later
-- ==================================================
-- User decorations overrides.
-- Dynamically loads Wallust generated colors from wallust-hyprland.conf.

local home = os.getenv("HOME") or ""
local config_home = os.getenv("XDG_CONFIG_HOME") or (home .. "/.config")
local radius = dofile(config_home .. "/hypr/radius.lua")
local helper_path = home .. "/.config/hypr/lua/user_decorations_helper.lua"
local ok, helper = pcall(dofile, helper_path)
local wallust = (ok and helper and helper.load_wallust_colors)
  and helper.load_wallust_colors(home .. "/.config/hypr/wallust/wallust-hyprland.conf")
  or {}

-- Follow Waybar's border palette, including the current appearance override.
local borders = { waybar_border = "2C2C2E", waybar_hover_border = "38383A" }
for _, css in ipairs({ "style.css", "appearance.css" }) do
  local file = io.open(config_home .. "/waybar/" .. css, "r")
  if file then
    for line in file:lines() do
      local name, hex = line:match("^%s*@define%-color%s+([%w_]+)%s+#(%x%x%x%x%x%x)%s*;")
      if borders[name] then borders[name] = hex end
    end
    file:close()
  end
end

local active_edge = "rgb(" .. borders.waybar_hover_border .. ")"
local inactive_edge = "rgb(" .. borders.waybar_border .. ")"

hl.config({
  general = {
    border_size = 1,
    gaps_in = 4,
    gaps_out = 6,
    col = {
      active_border = active_edge,
      inactive_border = inactive_edge,
    },
  },
})

hl.config({
  decoration = {
    rounding = radius.lg,
    active_opacity = 1.0,
    -- inactive_opacity = 0.95,
    inactive_opacity = 1.0,
    fullscreen_opacity = 1.0,
    dim_inactive = true,
    dim_strength = 0.1,
    dim_special = 0.8,
    shadow = {
      enabled = false, -- Disable the colored outline around windows.
      -- enabled = true,
      -- range = 2,
      -- render_power = 1,
      -- color = active_col,
      -- color_inactive = inactive_col,
    },
    blur = {
      enabled = true,
      size = 4,
      passes = 2,
      new_optimizations = true,
      xray = false,
      ignore_opacity = true,
      special = false,
      popups = false,
    },
  },
})

hl.config({
  group = {
    col = {
      border_active = active_edge,
      border_inactive = inactive_edge,
    },
    groupbar = {
      col = {
        active = wallust.color0 or "rgba(0f111aff)",
      },
    },
  },
})
