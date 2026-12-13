
-- The calendar uses the shared client motion for its contents.
apply_layer_rule({
  name = "waybar-calendar",
  match = { namespace = "waybar-calendar" },
  no_anim = true,
  blur = true,
  ignore_alpha = 0.1,
  dim_around = false,
})
