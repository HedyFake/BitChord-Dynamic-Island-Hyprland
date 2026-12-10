-- BitChord (Linux) — Hyprland rules, KoolDots Lua syntax.
--
-- Paste the layer rules into ~/.config/hypr/UserConfigs/user_layer_rules.lua
-- and the window rule into ~/.config/hypr/UserConfigs/user_window_rules.lua
-- (below the helper loader at the top of each file), then reload Hyprland.

-- Dynamic Island: blur behind the pill only (ignore its transparent margin),
-- and no compositor animation — the app animates the pill itself.
apply_layer_rule({
  name = "bitchord-island",
  match = { namespace = "^(bitchord-island)$" },
  blur = true,
  ignore_alpha = 0.5,
  no_anim = true,
})

-- Floating lyrics (Lirik mengambang): no compositor animation, so moving it
-- by drag and resizing the text never replays Hyprland's open animation.
apply_layer_rule({
  name = "bitchord-lyrics",
  match = { namespace = "^(bitchord-lyrics)$" },
  no_anim = true,
})

-- The window ⇄ island morph overlay: the app flies the snapshot itself.
apply_layer_rule({
  name = "bitchord-morph",
  match = { namespace = "^(bitchord-morph)$" },
  no_anim = true,
})

-- Main window: the morph replaces the open/close animation, so Hyprland's
-- own popin/fade would play twice. Remove `float`/`size` if you prefer the
-- window tiled.
apply_window_rule({
  name = "bitchord-main",
  match = { class = "^(com\\.music\\.bitchord)$" },
  no_anim = true,
  float = true,
  center = true,
  size = "(monitor_w*0.92) (monitor_h*0.88)",
})
