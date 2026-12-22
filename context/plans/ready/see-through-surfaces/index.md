# see-through-surfaces

Brief · resumable · reads: `context/lib/build_pipeline.md` §Compiler pipeline (steps 1–3, 6, 9, 12), §Ray traversal, §Build Cache, §Baked texture mips, §Custom FGD, §PRL section IDs · `context/lib/rendering_pipeline.md` §7.2, §7.3, §7.3a, §7.9, §10, §13 · `context/lib/resource_management.md` §3, §4.5–§4.7 · `context/lib/networking.md` §Combat authority, §World-LOS-only validation, §Level identity · `context/lib/entity_model.md` §7, §7c, §7d · `context/lib/scripting.md` §11 · `context/lib/testing_guide.md` §Resource bounds · `context/plans/done/E17--doors-as-occluders/` · `context/plans/done/E17--movers-block-shots-and-sight/` · `research.md` · read at 447e48475

**Sequence:** after `in-progress/E16--combat-allegiance` (shared shot filter, pass/stop vocabulary, parity digest).

## Problem
Owner-raised capability. A mapper cannot build a fence, a catwalk grate, a window, a portcullis or a glass door. Diffuse alpha is baked and never drawn from, and every static brush and every mover is solid to sight, light, shots and enemy perception alike (`research.md` §1, §3, §11).

When done, a brush wearing a texture with alpha holes is a fence: the player sees through the holes, walks on it, and shoots and is seen through it. A texture marked translucent is glass: seen through, lit, shot-proof. A height map gives holes and cracks visible inner walls. Light passes both. A mover wearing either behaves the same while it moves: a gate, a grate lift, a sliding glass door. The build says what it classed and why.

## Decisions
Placement: classes and rules are engine mechanism; which textures carry them is content, in the PNG and `materials.toml`. The compiler derives everything; the runtime reads what it baked.

**Class**
- **The texture decides** (owner). A static world brush (worldspawn, `func_group`, `switch`, `light_area`) or a mover brush is see-through when any side wears a see-through texture. No entity class, no editor flag: one fact for a novice or an agent to get right. Rivals: `research.md` §8.
- **`switch` and `light_area` keep their second job** (owner). A see-through switch keeps the use trigger and reach it has opaque. A see-through `light_area` emits from its drawn `_e` sides as an opaque one does: the holes do not dim it.
- **Three classes, per texture.** Opaque. Cutout: some base-level diffuse texel has alpha under one half, the draw's own cut. Translucent: by `materials.toml` only. `surface = "opaque"` overrides the alpha; no key forces cutout, since the holes are the declaration (owner). Class belongs to the texture name, never to one use of it. This spends diffuse alpha, the slot `resource_management.md` §4.7 held for the next per-texel input, and adds opacity to §13's closed material inventory.
- **A class pass reads diffuse alpha before the tree.** It covers each texture on a static or mover side. Divergence from `build_pipeline.md` step 9, "a refused build reads no texture": it becomes *bakes* no texture. The pass raises no texture failure. A missing diffuse reads opaque and stays the silent placeholder it is today; one that cannot be decoded reads opaque there and fails where it fails today (owner). Leak-only mode runs the pass.
- **Alpha-aware mips for see-through classes only.** Colour filters alpha-weighted; cutout mips hold the base level's share of texels passing the cut. The class folds into the sidecar key for those bundles. Every opaque bundle keeps its bytes and key.

**Compile**
- **See-through brushes leave the tree.** Divergence from step 2, "every brush stays in the tree". They bury no opaque or fluid face, shape no cell, seal no portal, sign no distance field and bury no light. So water flush against a glass tank wall still draws (owner). Opaque solid still clips their sides.
- **They seal nothing.** Space behind a see-through brush must be sealed by opaque brushes. A leak whose path crosses one names it.
- **Their faces are world faces.** Each side joins the static face list with a cell, chart, lightmap, shadowmask and streaming, as a wall's does; its texture's class picks the sweep.
- **Light passes** (owner). No face of a see-through brush, its opaque-textured sides included, is in any bake's occluder set, the distance field, the coverage proof, SH bounce or reflection capture, and none casts a dynamic shadow: a lone edge would draw a stray line under a grate that casts nothing. The runtime reads a static face's part of this from the BVH section (Wire format). Every face still receives every light term. This keeps step 12's *Never more closed than the walk*.

**Draw**
- **Cutout depth joins the pre-pass.** Cutout buckets leave the vertex-only sweep for an alpha-tested one: divergence from `rendering_pipeline.md` §7.2, for those buckets alone. Forward shades them under `Equal`, so each pixel shades once and every depth reader sees the fence.
- **Cutouts reflect with their holes** (owner). The planar mirror and the glossy floor layer cut cutout buckets as the main view does. A cutout bucket takes the glossy verdict as an opaque one does: the overlay redraws a surface at its own depth, so a hole draws no reflection. Baked reflections hold no see-through brush (Light passes), so a fence is missing from glossy walls, and from glossy floors at Low.
- **Blended world surfaces share one sorted stage** (owner). Translucent faces and fluid surfaces draw in one pass, where fluid surfaces draw today: depth-tested, no depth write, back to front. A unit is flat: one translucent world face, one translucent mover face at its pose, or a fluid volume's surface in one plane. Divergence from `rendering_pipeline.md` §7.3a, where whole fluid volumes sort, by bounds centre.
- **The unit in front draws over** (owner). Where two units share a pixel, the one nearer the eye there draws over the other; units that share none need no order, though an overlap an opaque surface hides still counts. Where no order of whole units can do that, as in a ring of overlapping panes, the units caught in it draw by nearer bounds, then a stable index. Two units flush in one plane have no nearer one: the stable index alone orders them. A still eye sees a still order.
- **Glass is lit as a wall is.** Specular and emissive add at full strength whatever the texel's alpha. Accepted limits, as §7.9 accepts its own: intersecting units, a pane over a ghost in front of it, smoke behind glass, fog compositing over glass.
- **Glass shows no reflection and appears in none.** A translucent bucket is never glossy: divergence from `rendering_pipeline.md` §7.3a Glossy world faces, whose verdict has one input. The overlay composites over opaque depth, and glass writes none. The planar mirror, water's screen-space reflection and the glossy floor layer show the wall behind a pane.
- **Depth in gaps and cracks is the existing march.** Alpha is tested (cutout) or read (translucent) at the marched texel. Under a height map the baker sinks every clear cutout texel to full depth, so holes show walls without a hand-matched map. Surface Depth Off flattens; it never un-cuts.
- **Translucent glass takes depth** (owner). A `glass` texture classed translucent marches at a shallow depth when it has a height map. Opaque `glass` stays flat, so `resource_management.md` §3 "flat by intent" narrows to opaque glass.

**Shots and sight**
- **Each class has a rule** (owner). Cutout passes shots and sight; translucent passes sight and stops shots; `shots` and `sight` override per texture. A damage path (hitscan, projectile, splash occlusion, an NPC's contact strike, the near-path test of an NPC's gun) reads `shots`; a perception path reads `sight`; every other query, movement first, stops at every class. A passed surface draws no impact, and the next surface on the line decides: divergence from `done/E17--movers-block-shots-and-sight`, where the nearest of static and mover wins. The pass/stop vocabulary is E16's.
- **An NPC holds its attack when its eye line meets a surface that stops shots** (owner). The fire gate asks this beside sight, with sight's timing and loss grace. An attack held so counts in `attacksHeldInActivity` as a near-path hold does, which is how a behaviour graph leaves; a contact strike that lands ends its own attack's hold, as a launched shot does. Combat-slot scoring asks both too, so an NPC takes no firing spot behind glass. Divergence from `entity_model.md` §7c What behavior sees, where the gate and scoring read sight alone and only a launched shot ends a hold. Opaque walls keep today's behaviour, and a shot past the near distance still flies as fired.
- **One rule on every peer.** Shooter prediction, host simulation and host hit validation read the one baked table (Wire format). Each static triangle's shot rule folds into the level content digest, and each mover triangle's joins with the second stride (owner): `networking.md` §Level identity puts a deterministic prediction input in the hash. Class and `sight` stay out: no client predicts from either. Host hit validation still ignores movers (§World-LOS-only validation).

**Movers**
- **Movers are a second stride** (owner). Each stride merges to `main` on its own, and the brief stays in progress until the second lands. The first is gated by every Automated group but Movers and every Manual row not marked second stride. Until the second, a mover wearing a see-through texture draws opaque, stops shots and sight, and warns.
- **A see-through mover brush seals no portal and blocks no light.** That covers the door's sealed portals, the mover probe channel and dynamic shadows. `done/E17--doors-as-occluders` foresaw a per-mover override key: the texture decides instead. Navigation gates are unchanged.
- **Mover faces draw by class.** Cutout mover faces are alpha-tested in the pre-pass and shaded under `Equal`, so `rendering_pipeline.md` §7.3 "no mover material discards" narrows to the colour pass. Translucent ones join the sorted stage, lit as a mover is.
- **A cutout mover's ghost shows its holes** (owner). A glass mover's ghost draws as any ghost does.
- **A shot that starts inside a mover reads the enclosing brush** (owner). A brush strikes it where it is, and shields the blast's far side, only when every side stops shots: an opaque or a glass door, as today. A brush with any side that passes shots does neither, and the sweep and the sightline meet its faces as they meet a static fence's. The mover geometry section gains each face's source brush (Wire format).

**Shipping**
- **Docs ship with it.** `docs/level_design.md`, `docs/map-agent-guide.md`, `docs/scripting-reference.md`, `docs/weapon-mounts.md` and the SDK's doc comments change in each stride that makes them false.
- **The build reports.** The Build Summary lists each see-through texture: class, where the class came from, its shot and sight rules, static and mover brush counts. It warns on partial alpha with no hole and no key.

**Not doing**
- Shadows through cutouts, baked or dynamic: follow-on, drafted next (owner).
- See-through skinned models and props: the class table covers world and mover brushes.
- Decals, blood, bullet marks: own planning session (owner).
- Per-texel hit tests; breakable glass; refraction; light tinted by glass.
- Probe reflections on glass: follow-on.
- glTF `alphaMode`; holes in the editor preview or in `postretro map render`.
- A player quality option: a class is gameplay, not a cost lever (`player_options.md` §4).

### Scripting surface
`<mod root>/materials.toml`. Every key is optional; a texture with no entry takes its class from its alpha and its rules from its class.

```toml
# Glass. Class must be declared: alpha alone never makes a texture translucent.
["windows/glass_cracked"]
surface = "translucent"     # "opaque" | "translucent"; absent: opaque, or cutout if the alpha has holes

# A perforated plate: cut by its alpha, but too solid to shoot through.
["grates/metal_perforated"]
shots = "stop"              # "pass" | "stop"; default: cutout pass, translucent stop

# Frosted glass enemies cannot see through.
["windows/glass_frosted"]
surface = "translucent"
sight = "stop"              # "pass" | "stop"; default: pass for both see-through classes

# A texture whose alpha holes should be ignored.
["trim/metal_edge"]
surface = "opaque"
```

`emissive` keeps its meaning beside these keys. A value outside a key's two warns and reads as the key absent. `shots` or `sight` on an opaque texture warns and is ignored. Depth still follows the name's prefix (`resource_management.md` §3), so cracked glass is named `glass_…`.

## Acceptance

### Automated
Class
- [ ] A diffuse whose alpha never drops under one half compiles its brush solid: every section but the class table, and from the second stride the mover geometry section, is byte-equal to a pre-change compile of the same map, and the run fails when no baseline is supplied. One texel under one half makes the brush see-through.
- [ ] The Scripting surface example, as a fixture whose `grates/metal_perforated` and `trim/metal_edge` diffuses each hold a clear texel and whose glass diffuses are partly clear, parses with no warning and yields the class and rules each comment states.
- [ ] A partial-alpha texture with no hole and no key warns once and compiles opaque. `shots` or `sight` on an opaque texture warns once each and changes nothing. A `surface`, `shots` or `sight` value outside its two, `surface = "cutout"` among them, warns with file and line and reads as the key absent.
- [ ] A warm build after a PNG edit that flips one texture's class equals a cold build of the edited map, and so does one after a `materials.toml` edit that flips it with the PNG untouched (pins S6, S7). The partial-alpha warning repeats on a warm build.
- [ ] Editing only `shots` or `sight` between two warm builds changes the class table, re-bakes no sidecar and misses no lighting, distance-field or navmesh entry; the `shots` edit changes the level digest and the `sight` edit does not (pin S8).
- [ ] Two texture names over identical PNG bytes, one forced opaque: each compiles by its own class, under two sidecar keys (pin S9).
- [ ] A map with no see-through texture emits the class table, one all-zero entry per texture name, and loads. A level without the table, with a count that differs from its texture names, with a class byte above 2, with an opaque entry holding a rule bit, with an unused rule bit set, with the no-shadow flag on an internal BVH node, or with another table version is refused, naming the fault (pin S10).
- [ ] A fluid-only texture with alpha holes gets a table entry: opaque, its sidecar bytes and key unchanged (pin S11).
- [ ] Two spellings of one texture in one map carry the same class and rules (pin S12).
- [ ] A `switch` wearing a cutout texture captures with its holes, passes a shot, and has the use trigger and reach it has retextured opaque.
- [ ] A free-standing `light_area` panel wearing a cutout texture with an `_e` map captures with its holes, resolves the emitter polygons it resolves retextured opaque, and bakes light on the wall it faces.
- [ ] `docs/level_design.md` gives each class, each `materials.toml` key with its default, the `glass_` naming rule, the rule that a see-through brush seals nothing, that an opaque-textured side of such a brush still draws solid and stops shots while the brush casts no shadow, and that the brush shows in no baked reflection, under a term that does not collide with §See-Through Volumes. `docs/map-agent-guide.md` says a retexture can open a leak. `docs/scripting-reference.md` says `brain.targetVisible` can read true through glass while every attack is held, and that `attacksHeldInActivity` counts those holds.
- [ ] The SDK's TypeScript and Luau doc comments for `attacksHeldInActivity`, the generated typedefs and `docs/weapon-mounts.md` say an attack held at a surface that passes sight and stops shots counts too, at any distance, and that a landed contact strike ends that attack's hold.
- [ ] The Build Summary names each see-through texture, its class, the source of the class, its resolved `shots` and `sight` rules and its static and mover brush counts.
- [ ] A build an SH gate refuses has baked no texture. A missing diffuse builds with its placeholder, classed opaque, with no new warning; a diffuse that cannot be decoded fails at the stage it fails at today.

Compile
- [ ] A see-through brush flush on a floor leaves the floor face under it; retextured opaque, it buries that face.
- [ ] Water flush against a glass tank wall keeps its face there, and a capture through the pane shows it; retextured opaque, the wall buries it.
- [ ] A pane filling a doorway between two sealed rooms leaves them joined by a portal; retextured opaque, the doorway seals.
- [ ] A map sealed from the void only by a see-through brush reports a leak naming that brush, and fails under `--fail-on-leak`. `postretro map leaks` names the same brush, and that run creates and changes no file (pin S13).
- [ ] The part of a fence embedded in a wall emits no face; a fence spanning two cells has a face in each.
- [ ] A see-through side lying on a plane the tree splits on, and one lying half a millimetre off such a plane, each emit exactly one face, listed in the cell in front of it.
- [ ] A floor texel under a grate, a probe beside a pane and the distance field around both bake the values they bake with the brush deleted.
- [ ] A grate texel under a static light bakes non-zero irradiance.
- [ ] A static light placed inside a grate brush lights the room around it; with the brush retextured opaque it is buried, as today.
- [ ] The navmesh covers a grate catwalk, and a path across it resolves.
- [ ] A pane clipped by a wall leaves the coverage proof with no hole and the reach cull on.
- [ ] A reflection probe facing a pane or a fence captures what lies behind it. A cutout plate with a sharp specular map derives the probe the same plate forced opaque derives; a translucent texture with that map derives none.
- [ ] A pane and a grate catwalk each larger than one lightmap chart compile and load: every face the atlas cut leaves draws in its class's sweep, and the floor texel under the catwalk bakes what it bakes with the brush deleted (pin S23).
- [ ] A switch with a pane or a fence across the corridor in front of it grows its use reach to that brush's near side and no further: the reach equals the one it takes with the brush retextured opaque.

Mips
- [ ] At every mip of a cutout, the share of texels passing the cut is within one texel of the base level's.
- [ ] A red bar on clear green texels stays red at every mip.
- [ ] An opaque texture's sidecar has the key and bytes a pre-change bake wrote, checked against a digest recorded before the change. Marking a texture translucent bakes its sidecar under a new key.
- [ ] A cutout with an all-mid-gray height map stores full sink under each clear texel and the plane under the rest.

Shots and sight
- [ ] Hitscan, a projectile and splash pass a cutout and stop at glass. Movement stops at both. Sight passes both. An opaque wall stops all of them.
- [ ] A hitscan and a projectile cross three fences in line and hit the target behind the last; a miss draws its one impact on the wall beyond (pin S1). With glass anywhere on that line the shot stops at the glass, before or after a fence, and draws its one impact there (pin S2).
- [ ] A hitscan, a point projectile and a projectile half a metre in radius each pass a grate laid flush on an opaque wall, and a fence two centimetres in front of glass, and stop at the surface behind it, with one impact there (pin S41).
- [ ] A muzzle-offset projectile fired through a fence lands on the crosshair point of the wall behind, not on the fence's plane. A muzzle pushed through glass launches from the eye and stops at the glass (pin S3).
- [ ] A hitscan, a projectile and a sight line cross the measured view's eight fence layers and reach what stands behind them (pin S27).
- [ ] A foot placed over a grate plants on the grate, and a dropped item rests on it, not on the floor beneath (pin S16). A player pressed against a wall on a grate catwalk stays grounded on it, and a vault finds the top of a fence (pin S26).
- [ ] `shots = "stop"` on a cutout stops hitscan, a projectile and splash in one tick and leaves an NPC's sight through it passing (pin S4); `sight = "stop"` on glass stops sight and still stops all three.
- [ ] An NPC that sees a player through a fence fires through it, with the fence six metres past the near distance, inside it, or between the NPC's eye and its muzzle, and no hold counts. One that sees a player through glass, inside the near distance or six metres past it, fires no shot and takes no firing spot whose shot line the glass crosses; offered a spot with a clear shot, it moves there and fires (pin S5).
- [ ] While glass holds an NPC's attack, `targetVisible` reads true and `attacksHeldInActivity` rises once per hold, never per tick; a graph row on that count leaves the activity (pin S5).
- [ ] At glass, an NPC out of its attack's range, still turning to its target or waiting out that attack's cooldown counts no hold; the hold counts on the tick the attack would have started. A clip-timed attack counts one for each moment it whiffs (pin S39).
- [ ] An NPC whose eye line an opaque wall blocks, its gun's near path clear, fires no shot and counts no hold, as today.
- [ ] When a target steps behind a pane mid-burst, under a graph that does not leave on lost sight, the same shots fly and the same shots are held as when it steps behind an opaque wall there on the same tick (pin S33).
- [ ] An NPC in contact range of a player across a pane strikes nothing, and one hold counts; across a fence it strikes (pin S34).
- [ ] Held at a pane, landed in the open, then held again, a contact attack with no clip moment counts two in an activity active throughout (pin S40).
- [ ] An NPC every one of whose candidate spots has glass on its shot line holds no spot and fires no shot; once the player leaves the glass, it takes a spot on its next decide and fires (pin S24).
- [ ] `shots = "pass"` on a translucent texture lets hitscan, a projectile and splash through, and an NPC fires through it; it still draws as glass and stops movement.
- [ ] An NPC behind a cutout carrying `sight = "stop"` does not see a player beyond it, fires no shot and takes no firing spot whose eye line the cutout crosses; with the key removed it sees, fires and takes the spot.
- [ ] An NPC whose eye sees the player past an opaque column still fires into the column when its gun line meets it past the near distance, as today.
- [ ] The host accepts a client's hitscan and pellet hits made through a cutout and rejects them through glass. A client's projectile stops at glass in its own prediction; the host's projectile validation is unchanged (pin S18).
- [ ] The host's march of a client splash shot passes a fence and lands the blast at the declared point on the wall beyond. With glass on the path it lands the blast at the glass, whatever point the client declared (pin S19).
- [ ] Two peers whose levels hold the same triangles fail parity when one texture's `shots` rule differs, and when the tables match but a different one of two brushes wears the cutout texture. They pass when only `sight` differs, or only class under one shot rule (pin S14).

Draw
- [ ] Forward's sampled-texture, storage and uniform budget pins hold unchanged.
- [ ] The alpha-tested pre-pass sweep and the sorted stage's glass pipelines each have a headless pin of their sampled-texture, storage, uniform and sampler counts, within device limits.
- [ ] Captured fixture frame: a pixel in a fence hole shows the far wall, a pixel on a bar shows the bar, and a soft-shadowed light whose occluder shades the far wall but not the fence leaves the bar lit and the wall in the hole dark.
- [ ] Captured glossy cutout plate: a solid texel shows its probe reflection, a hole shows the far wall with none of the plate's, and glass with a sharp specular map joins no overlay draw.
- [ ] Captured glossy grate over a glossy floor, at a tier that runs the floor layer, both reflecting a wall that stands clear of the grate on screen: at the middle of a hole the floor shows the reflection it shows with the grate deleted, and a bar shows its own (pin S35).
- [ ] A billboard in front of a pane draws untinted by it.
- [ ] Off-axis captures of a grate and of cracked glass, each with a height map, show inner walls at hole and crack edges. With Surface Depth off the holes still cut and the walls are gone.
- [ ] A `glass` texture with a height map and no `surface` key draws flat: a fixture wearing `test/glass_gloss_tiles` captures the same at Surface Depth On and Off.
- [ ] No face of a see-through brush, its opaque-textured trim included, is in any light's shadow draw ranges; the opaque wall beside the fence is, and so is that trim with the brush retextured opaque.
- [ ] Two panes of different tints in line draw far then near from either side: each view's pixel matches far-under-near, and differs from the reverse. So do a pane and a water surface, and a long pane near the eye with a short pane behind it (pin S17).
- [ ] A glass railing standing over a pool, its foot clear of the water and again exactly at its level, draws over the water, with the eye over that pool and with it on the far bank (pin S31).
- [ ] With the eye over a pool, a glass railing across it, water running on beyond, draws over the water, whether the nearer pane in view hangs under the water or stands beside the pool, crosses its level and has no water in front of it; the water draws over the first pane, and the second draws over the railing. Two hundred units in view, rings of panes among them, order without a panic (pin S37).
- [ ] A short pane standing in front of a longer one, off to its side so the long pane's bounds come nearer the eye, draws over it, with the pair square to the axes and turned forty-five degrees. So does the front one of two panes that share a pixel and each cross the other's plane without touching (pin S38).
- [ ] With the eye over a glass tank and moving, the far wall's inner face and the water's side flush against it draw in one order on every frame (pin S42).
- [ ] Two panes that cut through each other, and a ring of panes each in front of the next, each draw in one order on every frame while the eye is still (pin S17).
- [ ] A map with one fluid volume, its top alone in view, and no translucent texture captures byte-equal to a frame the pre-change build captured on the same machine, and the run fails when no baseline is supplied.
- [ ] A map with a pane and no fluid volume draws the pane. A frame with no unit in view records no sorted-stage pass (pin S25).
- [ ] After a level change the sorted stage queues only the new level's units on its first frame (pin S28).
- [ ] With a pane and a reflecting pool in view, the screen-space reflection pass, the planar water mask and the planar resolve record the draws they record with the pane deleted (pin S29).
- [ ] A wall behind a pane shows through by texel alpha; a static light's specular highlight and an emissive texel's glow, each on a clear glass texel, have the strength they have with the texture forced opaque.
- [ ] Final frame alpha is opaque wherever a see-through surface draws. (Regression guard: forward writes diffuse alpha to scene alpha today.)
- [ ] With planar reflections on, a fence beside water appears in the reflection with its holes. A pane is absent from the water's reflection at the planar and at the screen-space tier, and from a glossy floor's: each shows the wall behind it.
- [ ] First stride only, retired when the second lands: a mover wearing a see-through texture builds with one warning naming it, draws opaque and stops shots and sight, and `docs/level_design.md` says so.

Movers (second stride)
- [ ] A door whose closed brushes all wear a cutout or translucent texture lists no sealed portal; captured with the door forced to its closed dock, the room behind it draws. A glass panel brush in an opaque frame seals a portal only where the opaque brushes alone cover it. Retextured opaque, each door lists its portals as today and, forced closed, hides the room.
- [ ] A probe behind a closed see-through door bakes the mover-channel light it bakes with the door deleted; an opaque door there still darkens it.
- [ ] A warm build after a door texture's class flips equals a cold build of the edited map.
- [ ] No face of a see-through mover brush, its opaque-textured trim included, is in any light's shadow draws; the opaque mover beside it is.
- [ ] Captured cutout gate, docked and mid-travel: a hole shows the far wall, a bar shows the bar. With planar reflections on, the gate reflects with its holes and a glass door is absent from the reflection.
- [ ] A cutout gate's ghost shows the far wall through its holes under both ghost modes; a glass door's ghost, over clear texels, covers every pixel it covers with the texture forced opaque; an opaque mover's ghost captures as it does with the gate deleted (pin S36).
- [ ] A glass door and a static pane of different tints in line draw far then near from either side, docked and mid-travel: each view's pixel matches far-under-near and differs from the reverse. So do a glass door and a water surface. After a same-map restart a glass door sorts at its rest pose (pin S28).
- [ ] A short glass door sliding across a longer fixed pane draws over it from the door's side and under it from the other, at every captured point of its travel (pin S31).
- [ ] Hitscan, a projectile and splash pass a cutout gate and stop at a glass door, docked and mid-travel, in host simulation, in a client's prediction and in the host's march of a client splash shot (pins S15, S19).
- [ ] Movement stops at a cutout gate and at a glass door, and a closed gate still gates its navigation link. A foot placed over a cutout lift plants on it, docked and mid-travel, not on the floor beneath (pin S30).
- [ ] A shot crosses a static fence, a cutout gate and a second fence in line and hits the target behind them, with one impact on a miss, on the wall beyond (pin S15).
- [ ] A projectile whose centre a moving gate of cutout faces and opaque edges closes over flies on, and a blast centred inside that gate reaches a target on either side. A glass door closing over one strikes it where it is and shields its far side, as an opaque door does today; so in the host's march (pin S20).
- [ ] On one door, a projectile enclosed by the cutout infill brush flies on and one enclosed by the opaque frame brush is struck where it is; a shot that crosses the infill at a slant stops at the frame face it touches (pin S41). A projectile fired square through the middle of a docked gate of cutout faces and opaque edges, as a point and with a radius greater than the gate's thickness, reaches the target from every launch distance across one tick's travel, as it does through the same brush in worldspawn; one that flies in through a cutout face and meets an opaque side of that brush stops there (pin S20).
- [ ] On one door of an opaque frame, a cutout panel and a glass panel: a shot at the frame stops with an impact, one through the cutout panel passes, one at the glass stops. Sight passes both panels and stops at the frame. The frame draws opaque and is in a light's shadow draws; neither panel is (pin S21).
- [ ] An NPC sees a player through a gate and through a glass door, fires through the gate and holds fire at the door. When the door opens it takes a spot on its next decide and fires (pin S24). When the door closes mid-burst, the same shots fly and are held as when an opaque one closes (pin S33).
- [ ] Two peers whose levels differ only in the `shots` rule of a texture one mover wears fail parity, and so do two whose tables match while a different one of a mover's two brushes wears the cutout texture. They pass when only that texture's `sight` rule differs (pin S22).
- [ ] A client's hit declared through a glass door is validated as today: host validation ignores movers.
- [ ] A first-stride level with a mover is refused by the second-stride runtime, naming a recompile; so is a mover whose source brushes do not count up from 0 without a gap (pin S32).
- [ ] A mover wearing `test/glass_gloss_tiles` with no `surface` key captures the same at Surface Depth On and Off.
- [ ] Each new mover pipeline has a headless pin of its sampled-texture, storage, uniform and sampler counts, within device limits.
- [ ] `docs/level_design.md` says a mover brush wearing a see-through texture seals no doorway, hides no room and blocks no light, and passes shots and sight by its class; its lines on what a closed door stops, on light past a closed door and on the cut a door seals say they hold for opaque doors. `docs/scripting-reference.md` no longer says every closed door hides the target.

### Manual
- [ ] Playtest the fixture: walk a grate catwalk over a lit room, fight through a fence, shoot glass, stand at a glass railing over a pool, view the grate at grazing angles, pass a moving light over cracked glass, and carry a shadow-casting light behind a fence: no fence shadow, the wall beside it still shadows.
- [ ] Co-op at realistic latency: a client's shots through a fence land, and its shots at glass never do.
- [ ] Measure and report, GTX 1660 and Mac 5300M: GPU time of the pre-pass, forward and the sorted stage on a view through eight fence layers and a glass wall, against that view retextured opaque. Pin fixture, pose, resolution and tier.
- [ ] Measure and report, both machines: CPU time to order the sorted stage with two hundred units in view, panes and water sides mixed. Pin fixture and pose.
- [ ] Measure and report: cold and warm build time the class pass adds on the largest fixture map.
- [ ] The register screen on each floor-march pipeline the cut touches; and the mover screen and `Off` re-measure §7.3 requires, if a snippet shared with the mover pass changes shape.
- [ ] Second stride: the mover screen and re-measure, for every mover shader edit.
- [ ] Second stride playtest: raise a portcullis and shoot through it as it moves, ride a grate lift, fight across a sliding glass door. Co-op at realistic latency: a client's shots through a moving gate land.
- [ ] Second stride, measure and report, both machines: GPU time of the mover passes and the sorted stage on a view of four cutout gates and two glass doors, against that view retextured opaque. Pin fixture, pose, resolution and tier.

## Path
- **Chosen shape:** see-through sides project through the existing pocket projection as non-solid world faces; per-bucket sweeps draw opaque and cutout, the sorted stage draws translucent. **Strongest rival:** a fluid-style peeled section with its own pass, cheaper in the compiler and without baked light.
- **First slice:** one cutout fence brush between two sealed rooms, compiled non-solid with charted faces and drawn through the alpha-tested pre-pass. It falsifies face emission outside the tree, the riskiest assumption. **Second stride's first slice:** a cutout gate that seals no portal and passes a shot mid-travel.
- Seams and precedents: `research.md` §2 (per-bucket sweeps; the shadow reach and mirror merges; the floor march's own depth), §3 (one brush list and its readers; coplanar dedup), §4 (every occluder reader), §5 (resolver private to `texture_mips`), §6 (no query filter; `SurfaceTable`), §11 (movers). `FaceMask` is a precedent to weigh, not to mandate.
- Class pass cost: nearly every shipped diffuse is RGBA, so the pass decodes them (`research.md` §9). A memo holds alpha facts by file content; class is resolved per name on every build (pins S7, S9).
- The loader checks BVH node flags twice: `validate_bvh_structure`, and a `debug_assert!` in `decode_spatial`. Both learn the shadow flag.
- The tracer's triangle set changes, so `TRACER_EPOCH` bumps. Forward's shader can stay as it is for cutouts: the pre-pass owns the cut.
- The sorted stage: a translucent world unit is a BVH leaf, one face each today (`research.md` §2); its box is not its plane (pin S38). Plane side settles most pairs: a unit wholly on the eye's side of another's plane is in front. A screen-overlap test drops the pairs that share no pixel, which otherwise tie units in a false ring (pin S37); depth at a shared point settles the rest, piece by piece for a fluid unit. A pair that reads both ways, as two panes that cut through each other do, is a tangle by itself. The pairs form a graph, not a total order, so a comparator sort may panic on them. `FluidSurfaceRenderCollector::collect` is today's queue; the planar mirror's CPU-culled direct runs are the precedent for drawing sorted ranges outside the indirect sweeps.
- Shot and probe queries: `research.md` §6 (pins S1, S16). Reject passed triangles inside the cast: casting again from past the hit sticks on the same face at a radius, or skips a stopping face flush behind it (pin S41).
- Enclosure is a winding sum over the whole mover mesh. Summed over the triangles of the brushes whose every side stops shots, it answers the per-brush rule in one pass (pin S20).
- If deriving mover face ranges from their fans proves fragile, a per-face index count could ride the same version bump: a format change, so the owner's.
- `parse.rs` is past 800 lines: split first, behaviour-preserving, own commit.
- Doors: `drafts/bvh-leaf-clustering` (groups leaves by cell and bucket; a merged leaf breaks the one-face sort unit and mixes shadow flags), `drafts/E10--enemy-cover` (a grate is not cover), `in-progress/E26--map-cli-face-edits` (a retexture can now open a leak), `in-progress/signed-surface-height-windows-perf.md` (its `Off` baseline), `ready/E25--seamless-seam` (a see-through mover seals no portal, so its seam can never be blind). A mod's render profile already picks blend or dither for ghosts; glass could join that switch.

## Open questions
- Do see-through brushes bury each other's faces where they touch? — **delegated**
- A see-through side coplanar and same-facing with an opaque face: define the winner or warn. — **delegated**
- `glass` depth and the cut's look at distance, tuned by eye. — **delegated**
- A pane under an SDF-shadowed light: the half-res factor traces from pre-pass depth, which holds the wall behind the pane. Unshadowed, or the wall's factor. — **delegated**
- The author-facing term, beside `docs/level_design.md` §See-Through Volumes. — **delegated**

## Boundary inventory

| Name | Rust | Wire | TOML | JS / Luau | FGD KVP |
|---|---|---|---|---|---|
| Class key | per-texture class enum | `u8`: 0 opaque, 1 cutout, 2 translucent | `surface = "opaque" \| "translucent"`; cutout has no key | n/a | n/a |
| Shot rule | pass / stop | rules bit 0, set = pass | `shots = "pass" \| "stop"` | n/a | n/a |
| Sight rule | pass / stop | rules bit 1, set = pass | `sight = "pass" \| "stop"` | n/a | n/a |
| Casts no dynamic shadow | leaf-node flag | bit 1 of id 19's node flags | n/a | n/a | n/a |
| Mover face's source brush | per-face index | `u32` in id 43's face entry | n/a | n/a | n/a |

## Wire format
**First stride: new section, id 64** (63 is reserved by `ready/E25--seamless-seam`), the class table. Mirrors the per-texture table at the head of id 60.

- Little-endian. `u16` version, an exact-match epoch.
- `u32` texture count, equal to the TextureNames count; entries in TextureNames order.
- Per texture: `u8` class, `u8` rules. An opaque texture stores class 0, rules 0. A loader refuses a class above 2, an opaque entry with a rule bit set, and a set unused bit.
- Every map emits the section, as every map emits id 60. A level without it is stale and is refused; a map with no texture stores count 0.
- Beyond the shadow flag below, the runtime does not learn which static faces belong to a see-through brush.

**First stride: BVH, id 19, node flag bit 1.** Set on the leaf node of every face of a see-through brush: the face casts no dynamic shadow. No layout change. The loader accepts it on a leaf node, and refuses it on an internal one and any other unknown bit, as it refuses unknown bits today.

**Second stride: KinematicGeometry, id 43, version 9.**

- Each face entry gains a `u32` source brush after its texture index. A mover's brushes that hold a face are numbered from 0 in authored order, so entries start at 0 and each repeats the last value or adds one; a loader refuses any other sequence.
- The runtime reads version 9 alone and refuses an older one, naming a recompile. Versions 1 to 8 leave the decoder.
