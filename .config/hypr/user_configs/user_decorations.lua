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
local theme = dofile(config_home .. "/hypr/radius.lua")
-- Each shared edge adds two gaps. Split odd totals across opposite sides.
local near = math.floor(theme.tile_gap / 2)
local far = theme.tile_gap - near
local helper_path = home .. "/.config/hypr/lua/user_decorations_helper.lua"
local ok, helper = pcall(dofile, helper_path)
local wallust = (ok and helper and helper.load_wallust_colors)
  and helper.load_wallust_colors(home .. "/.config/hypr/wallust/wallust-hyprland.conf")
  or {}

hl.config({
  general = {
    border_size = theme.outline,
    gaps_in = { top = near, right = far, bottom = far, left = near },
    gaps_out = theme.inset,
    col = {
      active_border = theme.active_border,
      inactive_border = theme.inactive_border,
    },
  },
})

hl.config({
  decoration = {
    rounding = theme.window_radius,
    active_opacity = 1.0,
    inactive_opacity = 1.0,
    fullscreen_opacity = 1.0,
    dim_inactive = false,
    dim_special = 0.8,
    shadow = { enabled = false },
    blur = { enabled = false },
  },
})

hl.config({
  group = {
    col = {
      border_active = theme.active_border,
      border_inactive = theme.inactive_border,
    },
    groupbar = {
      col = {
        active = wallust.color0 or "rgba(0f111aff)",
      },
    },
  },
})
