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

-- Match the item borders in hypr/waybar/style.css (#2C2C2E).
local active_col = "rgba(2c2c2eff)"
local inactive_col = active_col

hl.config({
  general = {
    border_size = 1,
    gaps_in = 4,
    gaps_out = 6,
    col = {
      active_border = active_col,
      inactive_border = inactive_col,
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
      enabled = false,
      -- enabled = true,
      -- size = 0,
      size = 6,
      passes = 3,
      new_optimizations = true,
      xray = false,
      ignore_opacity = true,
      special = true,
      popups = true,
    },
  },
})

hl.config({
  group = {
    col = {
      border_active = active_col,
      border_inactive = inactive_col,
    },
    groupbar = {
      col = {
        active = wallust.color0 or "rgba(0f111aff)",
      },
    },
  },
})
