# shadows-through-cutouts

Brief · resumable · reads: `context/lib/rendering_pipeline.md` §4 (Promoted static lights), §5, §7.1 steps 6–8, §7.3 (Mover register cliff), §12 · `context/lib/build_pipeline.md` §Compiler pipeline step 12, §Ray traversal, §Build Cache · `context/lib/resource_management.md` §4.8, §4.9 · `context/lib/experimental_spikes.md` · `context/lib/testing_guide.md` §Resource bounds · `context/plans/done/see-through-surfaces/` · `research.md` · `live-experiment.md` · read at c8bcf3137, live side again at 58bee1db5

## Problem
Owner-raised capability. A fence, grate or gate casts no shadow, baked or live, so a caged lamp or a portcullis before a spotlight throws no pattern on the floor. `done/see-through-surfaces` left this out on purpose, as the next brief. When done, a brush with holes in its texture shadows the world through those holes: static ones under baked and live lights, moving ones under live lights, with nothing for the author to switch on. Some choices have no evidence behind them yet. A live experiment runs before this brief is promoted and settles how gates cast. A bake experiment inside the build settles whether fences dim probe light and whether glass dims light at all.

## Decisions
Placement: engine mechanism. Which brushes cast, and in what pattern, is content already in the PNG. No new key: an opaque wall has none either.

On the owner's Windows PC, get a slot from the build-slot session before every build, bake and engine run.

**Who casts**
- **A fence brush casts what it shows** (owner). Its holed sides cast bars and holes; its solid sides cast solid. A fence brush is one with a cutout side and no translucent side. A gate is one that moves; a static fence is one that does not. Replaces *Light passes* in `resource_management.md` §4.8 for fences: the stray edge that rule feared is now part of a whole shadow.
- **A brush with any translucent side casts nothing,** trim included, unless the owner rules otherwise after the bake experiment. It is today's rule, and a frame built as its own brush already casts.
- **A hole is a base-level texel the camera's cut drops.** Shadows never read smaller mips, relief or the far-hole fill: the first loses thin bars, the others follow the eye.
- **Baked and live agree on which sides of a fence block light.** One rule serves both, and under it a lamp inside a one-brush cage casts that cage's bars. Shadow maps draw the near side and bake rays hit both, so left alone the two would differ under slanted light.
- **No random or hashed holes.** They shimmer without temporal smoothing, and the technique's authors have a patent application this brief has not read (`research.md` §4). With them out, the brief needs no patent check of its own, unless dimmed probes or dimmed glass win (owner).

**Baked light**
- **Surfaces see holes; probe light does not** (owner, provisional until the bake experiment). Lightmap, shadow mask and animated weight maps trace the pattern and agree with each other. Everything else that traces ignores fences as today: probe direct light, bounce, probe depth, billboard scatter, the mover probe channel, light lists, light selection.
- **Soft light stays the default** (owner). A default light blurs a fence's shadow as it blurs every baked edge, so fine bars can melt together. The light's own softness key sharpens it: `_light_size` for a point or spot, `_angular_diameter` for a sun. A `light_area` has no such key.
- **Fences never count as walls.** They stay out of the coverage proof, the lead-in and embedded-emitter tests, the distance field and light burial. A hole in the proof turns the reach cull off for the whole map; a lead-in test that saw a fence would drop the floor samples it should shade.
- **No early answer beside a fence.** Wherever a fence can stand between a texel and its light, the texel takes its full sample set: the shortcut misses fine mesh. A texel no fence can shade pays nothing extra, under a sun too (`research.md` §2).
- **Moving a fence's texture or editing its holes re-bakes the surfaces it shades; recolouring it re-bakes no shadow.** Bounce light still re-bakes on a recolour, as for any texture, since its keys hold every texture's mean colour.
- **A level with no static fence keeps its bytes and its light cache entries.**
- **A `light_area` panel wearing a fence texture** lights what it faces as today, its holes dimming nothing. The rest of its brush casts as any fence does.
- **Sky** (`resource_management.md` §4.9). A sky side on a fence brush now casts solid and still admits no sun. A sun ray ends at the sky nearest its receiver, so a grate before the sky shades and one beyond it does not.

**Live light**
- **Static fences cast wherever the static world does:** dynamic lights, and the promoted lights' depth that movers and characters read, the second provisional until the bake experiment. A character behind a fence then shows the pattern while its light is promoted, and plain probe light otherwise.
- **Gates cast wherever opaque movers do,** and nowhere new: not from the sun, an area light or a baked light that is never promoted.
- **Opaque casters keep their pipelines and their draws.** Only holed faces run a fragment stage. Casting changes no shadow receiver, so no binding is added and the mover shader stays where it is at the register cliff. Only the performance stride may touch a receiver.
- **A static fence's baked and live halves ship together.** Apart, a character would be striped on a lit floor.
- **Gates come first and may merge alone** (owner). They need no rebuild. Near a promoted light a gate's shadow falls on characters whichever way the bake experiment goes.

**Experiments**
- **The live experiment is separate and comes before promotion** (owner). `live-experiment.md` is its prompt, and its findings come back to this draft. Its code does not ship.
- **The bake experiment opens the static half, with a stop.** Probe light behind a fence: ignoring it, and dimmed by the share of the texture that is solid, each with and without bounce. The ignoring bake is also drawn with static fences left out of the promoted lights' depth, so characters and movers take no pattern from a baked light while floors keep theirs. Glass, compared alone: ignored, and dimming baked light by its alpha (owner), with and without bounce.
- **Its scenes** (owner): a caged lamp, a grate before a spotlight and a fine mesh, each at the default light size and at `_light_size 0`; a character, water, a door and a lift under a grate, since all read probe light; a lit room behind a glass pane; and a sunlit map with one fence, for bake time.
- **The owner then rules on** probe light, and whether gates dim it too if fences do; characters near promoted lights; glass; and whether the build should hint that a light is too soft for its fence. Static fences wait for this ruling.
- **A ruling that changes a Decision** restates it and its rows first. A losing variant leaves the tree.

**Last, a performance stride** (owner)
- **Measure the finished build, stop, then optimise.** It starts once gates and static fences both cast. That work may merge before the stride. The owner picks what to build from the figures.
- **It covers shadow and see-through costs only.** The candidates in `research.md` §6 are where it starts, not a list it owes.
- **An optimisation changes no picture.** One that would goes to the owner first, with frames.

**Not doing**
- Glass dimming live light. Shadow maps hold depth alone, so it needs a second layer every receiver reads. If the owner takes baked dimming, a moving lamp still shines through at full strength, and a glass door darkens nothing.
- Coloured light through glass; shadows from skinned models' or sprites' holes.
- Fences drawn in baked reflections. They stay absent, as today, though a reflected floor shows their shadow.
- Fences under an SDF-shadowed light: its field's voxels are half a metre.
- Working around the four mask owners per face (owner): a gate under a promoted light reaches the world only through that mask.

## Acceptance

### Automated
Experiments ran correctly
- [ ] With probes ignoring fences and glass ignored, every probe-light section equals the build before the experiment.
- [ ] A texture with no hole dims probe light as an opaque wall does, and one that is all hole as no wall does. Glass at full and at zero alpha do the same.
- [ ] With static fences left out of the promoted lights' depth, a character at a light's full weight is lit as with the fence deleted, the floor keeps its bars, and a gate still stripes both.

A fence casts what it shows
- [ ] On the floor behind a fence whose bars and holes are wide against the light's blur, under a static light, a dynamic spot and a dynamic point light in turn, the middle of a hole's shadow is lit as with the brush deleted and the middle of a bar's is dark. Retextured opaque, both are dark.
- [ ] The same fence under a static spot at `_light_size 0` and a dynamic spot of equal place, cone and strength: both floors show the same number of bars, and each edge, taken at half light, lands within one lightmap texel of its twin. Square on and slanted, on a brush thick enough for its two sides to separate.
- [ ] A lamp inside a one-brush cage throws bars on the walls, baked at `_light_size 0` and live.
- [ ] A fence's opaque trim casts solid, baked and live. A pane casts nothing, nor does its brush's trim, nor a brush wearing both a fence and a glass texture.
- [ ] `surface = "opaque"` on a holed texture casts solid.
- [ ] A fence's live shadow does not change when its texture's smaller mips are painted solid, when the texture gains a height map, or when the camera moves.
- [ ] Under a static light that holds one of the face's shadow masks, the highlight goes dark under a bar and stays under a hole. An animated light's pattern matches the static one's.
- [ ] Sun through a grate below a sky face stripes the floor; a grate above that face shades nothing. A fence brush with a sky side casts that side solid.
- [ ] A fence-textured `light_area` lights the wall it faces as it did before this change, and its brush casts bars under another light.

No false light or dark
- [ ] Across a mesh with strips from a quarter texel to two texels wide, every lightmap texel equals the same bake with every shortcut off, under a spot, a light panel and a sun. Every animated weight does too, under an animated spot.
- [ ] On a sunlit map with one small fence, a texel the fence cannot shade traces as many rays as with the fence deleted.
- [ ] A fence standing on a floor removes no sample from the texels at its foot, and its shadow raises no texel-step warning.

What does not move
- [ ] A map with no static fence keeps every section's bytes and hits every light cache entry a build before this change wrote. One such map holds glass, and one a gate. The run fails when no baseline is supplied.
- [ ] A map with a fence keeps the probe, probe depth, billboard scatter, mover light, light selection and distance field sections it has with the fence deleted. Its light lists drop no light they hold with the fence deleted.
- [ ] A fence clipped by a wall, and one filling a doorway, leave the coverage proof with no hole and the reach cull on.

Warm builds
- [ ] A warm build equals a cold one after each: a fence's texture shifted, scaled or turned; a hole painted in or out; the texture swapped for another fence's; the fence moved, added, removed; its class flipped to opaque, to glass and back. The map holds thin opaque strips that shade the same floor, under a spot and under a sun.
- [ ] The first build of a fence map over a cache from before this change equals a cold one. The run fails when no such cache is supplied.
- [ ] Recolouring a fence without touching its holes misses no lightmap, shadow mask or animated weight entry. An edit to one fence misses none of those for a light that does not reach it.

Movers
- [ ] A gate's shadow on the floor and on a character shows its holes docked, mid-travel, on the tick it reverses, and at its rest pose after a same-map restart. Its frame casts solid.
- [ ] On one door of an opaque frame, a fence panel and a glass panel: the frame casts solid, the fence its bars, the glass nothing.
- [ ] A gate alone before a static light promotes it and casts its bars. A glass door promotes it and casts nothing.
- [ ] A character behind a static fence at a promoted light's full weight shows bars; at weight 0 it is lit as with the fence deleted.
- [ ] If gates merge first, that build gives a map with static fences the same section bytes as before, and those fences shade neither floor nor character, live or baked.

Bounds
- [ ] A cached light fills its static fences once, and not again while its key holds. A frame with no holed caster in reach records no draw through the new pipelines.
- [ ] Recording fence and gate casters allocates nothing per frame, and the change adds no shadow map.
- [ ] Each new pipeline has a headless pin of its bindings within device limits. The receivers' pins hold unedited until the performance stride, which may re-pin a shader it changes only after its registers are screened.
- [ ] A level built before this change loads. Its static fences cast nothing until rebuilt; its gates cast at once.
- [ ] `docs/level_design.md` says which brushes cast, what a mixed brush does, which lights a gate casts under, how wide a bar must be to hold up under each kind of light, and that a default-size light softens fine bars away, with the key that sharpens each kind of light. The fixture READMEs no longer call a fence shadow wrong. The `context/lib/` passages `research.md` §5 names state the new rule. `docs/changelog.md` says static fences change on rebuild and gates at once.

Performance stride
- [ ] Each optimisation draws the same frames as with it off, except a change the owner took from frames. The run fails when the optimisation skipped nothing, and only a test can turn it off.
- [ ] That holds under a dynamic spot, a dynamic point light and a promoted light, for: a gate at rest, starting, reversing and stopping; a character entering and leaving the light, animating on the spot, removed while it stands there, and dropping out of view and back as the camera turns; a dynamic light moving, turning and changing its range; a light giving up its shadow map to another; a same-map restart, and a load of another map.
- [ ] An optimisation that skips shadow lookups also matches on flat, normal-mapped and raised surfaces lit from in front, edge-on and behind, highlights included.

### Manual
- [ ] Bake experiment, reported in `findings.md`: brightness at probes behind the fence, direct, bounce and summed, for each variant; the change a character shows as promotion fades, for each; room brightness behind today's glass textures, on and off; pictures of every scene the Decision names; cold bake time, and warm time after a small edit to the holes; bake time of the sunlit map with its fence and without.
- [ ] `findings.md` records the owner's ruling after the bake experiment and after the performance measurements. Beyond what the experiment needs, the static fence work starts after the first. No optimisation starts before the ruling on the measurements. No switch or code for a losing variant is left: search the tree.
- [ ] Playtest: a caged lamp, a grate over a lit room, a portcullis rising before a spotlight, a character walking behind a fence as promotion fades, a baked and a live pattern side by side.
- [ ] Look at fog beams through a grate under a dynamic spotlight.
- [ ] Measure and report, both machines: GPU shadow passes with four gates in reach of several lights, and with static fences around a moving light.
- [ ] Measure and report: cold and warm Lightmap Bake on a stress map dense with fine mesh, against the map with its fences deleted.
- [ ] Performance stride, reported in `findings.md` before the owner picks: GPU and CPU time each candidate could save, on both machines, priced by a throwaway change where pass timings cannot show it; and why a gate or glass pixel costs more than a solid mover's. After each optimisation: the same figures again, and the Mac register count of any shader it touched.

## Path
- **Chosen shape, bake:** fences in a tree of their own, asked only by the surface tracers after the wall tree answers clear. `SkyFaces` and `SkyTree` are the precedent. Walls, proof, probe tracers and their keys then stay as they are. **Rival:** one tree with a class per triangle, one walk instead of two, but every reader of `occluding_faces` and every probe key would have to learn to skip fences.
- **Another rival, bake:** average the holes over each ray's footprint and take fewer rays. It counts a fence's bars twice (`research.md` §3).
- **Chosen shape, live:** a second, alpha-tested depth pipeline for holed ranges, static and mover.
- **First slice:** one gate under one dynamic spot, then the rest of the gate work, whose pipeline draws the promoted fences the bake experiment needs. That experiment is mostly throwaway outside the surface tracers.
- Surface seams: the shadow closures in `chart_walk.rs` (its clip closures stay on walls), `shaft_cull.rs`, `shadowmask_bake/estimate.rs` and its memo, `animated_light_weight_maps/face_bake.rs`. A tile no wall crosses skips tracing, so the shaft cull must ask about fences too. It also says which texels need the full set, except under a sun: there, test the fence's bounds swept along the sun's disc.
- Leaving static fences out of promoted depth needs no new split: the fills already know their kind through `RegionWorld`.
- Hit test: `TraceRay::hit` returns barycentrics that `ShadowSegment::meets` drops. A tolerance hit can fall outside the triangle, so read the texture at the nearest point on it. A remembered blocker stays valid when the hole test runs inside the same check.
- Cost: class each fence triangle once as all solid, all hole or mixed; only mixed ones read pixels (`research.md` §4).
- Holes: the class pass already decodes each diffuse and keeps its lowest alpha in stage `diffuse_alpha`; a one-bit mask fits beside it. A digest of mask and projection in the fence's key answers shift and repaint alike. Fences enter a key only where a level has one, and `TRACER_EPOCH` stays, so every surface key must hold them, stage keys included: an old entry for a fence map would hit otherwise. Warm diffs compare triangle ids, so they must see the same change (`research.md` §2). Also: a baseline from before this change lists no fences and must read them as added, and a fence that comes or goes changes which texels take the full set, not only those its shadow crosses.
- Flag: `BvhPrimitive::see_through` is one bool. `BVH_NODE_FLAG_NO_SHADOW` now needs glass apart from fences.
- Live ranges: `ShadowReachIndex` merges across materials, which is right for solid ranges. Holed ones split by material. `ClassedFaces::shadow_runs` drops whole see-through brushes and needs the same split. With no BVH, `ShadowWorldDraws` draws the whole index buffer, glass included: split that path too.
- Pipelines: keep bind groups contiguous; `ghost_pipeline.rs` documents the wgpu 30 gap trap. Texture coordinates are already in the bound vertex buffer.
- Fixtures: `tools/gen_see_through_maps.py`. The live experiment's script may be reused. Missing today: thin bars, a caged lamp (live lights clip anything within 0.1 m, so keep the bars further off), a fence under the sun, one fence under twin static and dynamic lights, a promoted light with a character behind a fence, water with a door and a lift under a grate, a lit room behind a pane, a mesh stress map.
- Tests and doc phrases that state the old rule: `research.md` §5.
- Sibling drafts: `drafts/bvh-leaf-clustering` must keep holed faces apart in shadow ranges too; `drafts/anim-weightmap-exact-skips` edits the same weight-map walk, and its skips must ask about fences.

## Open questions
- Which sides of a fence block light, within the Decision above: near side only with an exception for a light inside, or both sides? The live experiment compares them. — owner: drafting session, from its findings — **blocks build**
- Thin bars: accept the distance at which they break up, or hold them with shadow-only mips that keep the most solid texel, which fattens them and restates the hole rule? Recommended: accept, unless the pictures look bad. — owner: engine owner, from its findings — **blocks build**
- Does the hole test cost little enough for a second pipeline with no limit on gates per light? — owner: engine owner, from its findings — **blocks build**
- Fog beams through a grate: keep them if they look right, else record the limit. — **delegated**

## Wire format
BVH, id 19: no layout or version change. Node flag bit 1 still means *this leaf casts no dynamic shadow*. The compiler now sets it on every face of a brush with a translucent side, and no longer on a fence's. The loader's checks are unchanged. The runtime takes a leaf's holes from its material's class in id 64. An engine from before this change casts a new level's fences as solid under live lights. That is accepted: engine and compiler ship together.
