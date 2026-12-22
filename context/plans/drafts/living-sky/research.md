# living-sky — research

Source read at `b95ea158`. Symbols, not line numbers. The brief concludes; this file holds what it concluded from.

## 1. Mockup
`mockup.html` is self-contained WebGL2; open it in a browser. It uses the engine's texel reconstruction and tonemap formulas, stand-in art, and the owner's picks as defaults. It was run only on a software renderer, so it says nothing about cost.

What it settled:
- A flat deck seen from the ground can only hide tower tops. Roofs above cloud need an upright bank, drawn between skylines by list order.
- Wind carries the depth cue. Crossing a rooftop barely moves a deck 300 m up.
- A bank that scrolls round a full ring runs with the wind ahead of the viewer and against it behind. Crosswind at the strip's centre, over at most 180°, keeps one direction.
- State must be decided before blending: four reads a pixel for each map a layer uses.
- Analytic derivatives of the plane and the cylinder keep the horizon stable; screen derivatives break at the strip's seam.
- A strike that lit the clouds broadly whited out the sky. The bolt's texels glow; the clouds round it barely do.

Not carried over: the searchlight, the noodle sign as its own billboard (it becomes a strip), and the "Swallow the tops" mode.

Differences to expect: the mockup hashes stutter per texel; the brief seeds it from the painted values. Its strips drift round the full ring.

## 2. Shape
- **Sky-face sweep** (chosen). Forward already draws glossy buckets as a second pipeline sweep (`forms.masked`, `forms.written` in `renderer_forward_frame.rs`). A sky bucket is another. Hidden pixels cost nothing, each room can differ, and depth is a wall's.
- **Full-screen sky after opaque.** One sky a level. Needs a hole in the depth buffer where the sky shows, and the compiler gives none: space outside the sealed level is flooded and dropped (`visibility::find_exterior_leaves`).
- **Second scene from a sky camera.** Real parallax and modelled buildings, for a second visibility walk, second lighting set and second streaming demand. A `strip` with a distance gives most of the look. Not foreclosed: it would be a layer kind.

## 3. Compiler
- Every static face takes one path: draw, BVH (`bvh_build::collect_primitives`), one lightmap chart, collision trimesh. `BrushSide.texture` is the only per-face carrier. No texture name is reserved today.
- `materials_toml.rs` reads `<mod root>/materials.toml`; a broken file warns, names file and line, and never stops the compile. `prl-build` does not evaluate the mod manifest, so a sky declared in script would be invisible to it.
- `light_sun` is `LightType::Directional`. Any ceiling face blocks it.
- `segment_clear_remembering` returns at the first blocker the traversal yields, or at the remembered one. Neither is the nearest. A sky test after the fact cannot tell a beam before the sky from a room beyond it.
- Tracers outside that function: `ray_clear`, `gather_hit`, `bounce_hit`, the reflection tracer's `closest_hit`.
- A bounce ray that meets a face gathers light there by the face's albedo (`sample_radiance_rgb`). An unmarked sky face would bounce sunlight in its placeholder PNG's colour. `SKY_COLOR` is the value for a ray that meets nothing; a sky face is met, so the second stride needs no change to it.
- Section ids: 63 is `ready/E25--seamless-seam`'s, 64 is `see-through-surfaces`'. 65 is free.

## 4. Textures
- `.prm` slots are diffuse, specular, normal, emissive, with fixed formats (`format_allowed_for_slot`) and mips. Order and cycle maps fit none: block compression or filtering changes when a texel acts.
- Forward fragment sits at 16 of 16 sampled textures and 8 of 8 storage buffers. A sky needs its own pipeline layout.
- Example sky, decoded: planes of 256² and strips of 768×112, four or five images each: about 3 MiB. The 32 MiB bound is ten of those.

## 5. Control
- `setGhostAudio` is the precedent for a level-wide setter with no target: a system reaction; host applies at its next tick in call order; ramps by `periodMs` on script time; one level-scoped envelope record; a client rebases a ramp only when the host's changes; level unload restores the declared value (`networking.md` §Current contract, `scripting.md` §10.4).
- Rival: a bound presentation target, as emissive volumes are (`WirePresentationBinding`, kinds 0–3). It is keyed by an authored origin, which a sky has none of, and every-machine writes would need its override rules.
- Rival: named events ("strike"). A late joiner misses an event; a value survives.
- `ValueClamp`: at most 4 of full range a second, so 250 ms across, and 3 flashes a second. Judged as a full-screen change, so it is conservative for a sky that fills part of the view.
- The flash limiter is on by default and only the player can turn it off (`player_options.md`).

## 6. Second stride
- Sky light reaches surfaces as indirect light through the probes. The lightmap holds direct light from authored lights only.
- The baked sky uses each control's authored start. Light that follows a blackout would need a bake per state.
- Colour, images, strip placement, moon and glow feed the light cache key. Speed, cycle, edge and wind do not.
