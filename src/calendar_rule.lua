
-- The calendar animates its own contents for exactly 150ms.
apply_layer_rule({
  name = "waybar-calendar",
  match = { namespace = "waybar-calendar" },
  no_anim = true,
  blur = false,
  dim_around = false,
})
