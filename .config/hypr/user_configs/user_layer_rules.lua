-- ==================================================
--  KoolDots (2026)
--  Project URL: https://github.com/LinuxBeginnings
--  License: GNU GPLv3
--  SPDX-License-Identifier: GPL-3.0-or-later
-- ==================================================
-- User layer-rule overrides template.

local user_layer_rules_helper = nil
do
  local source = (debug.getinfo(1, "S") or {}).source or ""
  local source_path = source:match("^@(.+)$")
  local source_dir = source_path and source_path:match("^(.*)/[^/]+$") or nil
  local home = os.getenv("HOME") or ""
  local candidate_paths = {
    source_dir and (source_dir .. "/../lua/user_layer_rules_helper.lua") or nil,
    home ~= "" and (home .. "/.config/hypr/lua/user_layer_rules_helper.lua") or nil,
    home ~= "" and (home .. "/.config/hypr/user_layer_rules_helper.lua") or nil,
  }

  local tried_paths = {}
  for _, helper_path in ipairs(candidate_paths) do
    if helper_path then
      table.insert(tried_paths, helper_path)
      local f = io.open(helper_path, "r")
      if f then
        f:close()
        local loaded_ok, loaded_helpers = pcall(dofile, helper_path)
        if loaded_ok and type(loaded_helpers) == "table" and loaded_helpers.apply_layer_rule then
          user_layer_rules_helper = loaded_helpers
          break
        end
      end
    end
  end

  if not user_layer_rules_helper then
    error("Failed to load user_layer_rules_helper.lua from: " .. table.concat(tried_paths, ", "))
  end
end

local apply_layer_rule = user_layer_rules_helper.apply_layer_rule

-- Fast, non-overshooting motion for transient menus.
hl.curve("menuEnter", { type = "bezier", points = { { 0.16, 1 }, { 0.3, 1 } } })
hl.curve("menuExit", { type = "bezier", points = { { 0.4, 0 }, { 1, 1 } } })
hl.animation({ leaf = "layersIn", enabled = true, speed = 1.5, bezier = "menuEnter", style = "fade" })
hl.animation({ leaf = "layersOut", enabled = true, speed = 1.1, bezier = "menuExit", style = "fade" })
hl.animation({ leaf = "fadeLayersIn", enabled = true, speed = 1.5, bezier = "menuEnter" })
hl.animation({ leaf = "fadeLayersOut", enabled = true, speed = 1.1, bezier = "menuExit" })

for _, namespace in ipairs({ "rofi", "logout_dialog" }) do
  apply_layer_rule({
    name = "menu-motion-" .. namespace,
    match = { namespace = namespace },
    animation = "fade",
  })
end

-- Nox notifications owns its reveal transition; avoid a second compositor fade.
for _, namespace in ipairs({ "nox-notification-center", "nox-notification-popup", "arch-system-osd" }) do
  apply_layer_rule({
    name = "menu-motion-" .. namespace,
    match = { namespace = namespace },
    no_anim = true,
  })
end

-- Layer effects cover the entire buffer, including click targets and the
-- transparent space reserved for animated popup content. Keep these clear.
apply_layer_rule({
  name = "desktop-popup-transparency",
  match = {
    namespace = "^(waybar|waybar-calendar|waybar-battery-menu|arch-connectivity|nox-quick-settings|nox-notification-center|nox-notification-popup|arch-system-osd|arch-notify-backdrop|nox-quick-settings-backdrop|nox-stack-backdrop|spotlight|arch-spotlight-menus|workspace-layout|wallpaper-picker|web-search|rofi)$",
  },
  dim_around = false,
  blur = false,
  blur_popups = false,
})

-- The calendar animates its own contents for exactly 120ms.
apply_layer_rule({
  name = "waybar-calendar",
  match = { namespace = "waybar-calendar" },
  no_anim = true,
})
