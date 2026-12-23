# movement--blocking-volumes

Brief · compact · Epic 11 · reads: `context/lib/movement.md` §1 §2 §4 §6, `context/lib/entity_model.md` §7, `context/lib/build_pipeline.md` §Custom FGD §Navigation bake §PRL section IDs, `context/lib/networking.md` §What gates · read at f802b3cd

**Sequence:** build after `movement--slope-following` lands. It reworks the same controllers and navmesh bake, and until it does, a ramp slows a run to a crawl. `see-through-surfaces` also sorts collision queries by purpose; whichever lands second fits the other's rule.

## Problem

Owner-requested capability (2026-12-23), for need seen on stairs and foreseen at level edges. A mapper cannot place anything that blocks movement and is not drawn: collision is built from visible triangles alone. So nothing holds players in bounds without a visible wall, and nothing smooths a stairway. `movement--slope-following` ends the stall on stairs, but the eye still jumps about 0.4 m at each 16-unit riser. When this is done, a mapper or an agent places an invisible brush that bodies treat as solid and nothing else notices. Players stay where the level wants them, and walk four dev-map stairways as smoothly as a ramp.

## Decisions

Placement: the compiler records convex shapes and whom they stop. The engine decides which queries meet them. The map chooses where they go. E24 planned clip volumes after convex mover collision and mesh cleanup; this comes first, because it needs neither.

- **A brush entity, `blocking_volume`** (owner). Unreal uses this name for the same thing. "Clip" already means animation clips and a `postretro map` verb. Glass and sky go by texture because they are surfaces; this has no surface, so it joins the `*_volume` classes. One entity may own several convex brushes; their textures mean nothing.
- **It stops everyone unless `blocks` narrows it** (owner). `players` or `npcs` names the one kind it stops; a missing or blank key means both. Any other value, or an entity with no brushes, fails the build and names the entity and its position: a silent fallback would leave a hole the author cannot see.
- **To a body it stops, it is a static wall or floor of that shape.** Every way a body moves or is placed obeys it: walking, falling, stepping, dashing, vaulting, standing up, knockback, push, teleport and seam arrival, a mover's push. A pawn can stand on it and vault onto it, so a barrier must top what a jump and a vault reach together. The inside counts as solid, and the tick overlap invariant holds against it.
- **A ramped stairway plays as a slope** (owner, 2026-12-23). Jumps gain climb, slides pick up speed, and `slopes` applies, where bare stairs do none of this (`movement.md` §2). An invisible ramp and a drawn one never differ, and the mapper chooses per stairway. The mapping docs say so.
- **Everything else passes.** Shots, splash, NPC contact strikes, sight, light, sound, foot planting and corpses meet only what is drawn. A foot on a stair ramp lands on the tread, and a body that dies on one settles onto the stairs.
- **A dropped item lands on what is drawn, never past a volume that stops players.** With no spot on the near side the item stays in hand, as it does today where no floor is found. Otherwise a player throws a weapon out of reach for good.
- **NPC routes respect it.** `build_pipeline.md` §Navigation bake promises never to mark walkable what collision rejects. So a volume that stops NPCs shapes the navmesh: ground inside it is not walkable, and its own top is. A `players` volume leaves the navmesh alone.
- **It is not world geometry.** It never seals a leak, shapes cells or portals, casts or receives light, or draws. A map keeps every other section byte for byte.
- **Peers must hold the same ones.** Clients predict against volumes that stop players, so those join the level content digest. An `npcs` volume stays out: only the host moves NPCs.
- **The engine can show them.** A dev-tools overlay outlines each volume, told apart by whom it stops. The build reports how many it wrote, and warns when a player spawn or a teleport destination has no room to stand because of one. An author who cannot see a mistake needs to be told.
- **Stair ramps sit one map unit above the step edges.** There a capsule moves exactly as on the bare ramp; flush with the edges it can lose a little speed (`research.md`). The mapping docs teach this.
- **The hand-made stairways get ramps now** (owner): the three in `campaign-test` and the one in `reflection-probes-test`. Full width, from the floor before the first riser to the landing.
- **Non-goals.** The stairways in generated stress maps: `tools/gen_stress_map.py` buries their upper steps in the mezzanine, so a ramp cannot save them. The owner wants the generator fixed and those ramps added in a new branch, once this branch's PR is open (roadmap, Epic 11). Volumes that ride a mover, or switch on and off in play. Moving static collision to convex shapes, a later E24 step. Easing the camera over steps on stairs with no ramp.

### Scripting surface

None in script. The mapper's surface, as `.map` text:

```
{
"classname" "blocking_volume"
"blocks" "players"
// one or more convex brushes
}
```

## Acceptance

### Automated

#### Whom it stops
- [ ] Three volumes, with no key, `players` and `npcs`, each meet a walking player and a walking enemy: the first stops both, and each other stops only the kind it names. A blank `blocks` acts as no key.
- [ ] `blocks "player"`, `blocks "all"` and a `blocking_volume` with no brushes each fail the build, naming the entity and its position.
#### As a wall and a floor
- [ ] A boundary of volumes around an open floor holds a player who runs, dashes, jumps, slides, vaults and is knocked into it, at corners and where two volumes meet. One an enemy is knocked or leaps into holds the enemy.
- [ ] A player stands on a volume's flat top, vaults onto one within vault reach, and is refused by one above it. A crouched player under one cannot stand up. Removing the volume permits each refused case.
- [ ] A teleport and a seam arrival into a volume that stops players resolve as one into a wall does. The same arrivals into an `npcs` volume succeed.
- [ ] A mover pushes a player against a volume and responds as it does with a static wall there. With an `npcs` volume there, it pushes the player through.
- [ ] No body ends a tick overlapping a volume that stops it past the shipped invariant, across every row here.
- [ ] On a ramp volume over stairs, a running jump, a slide and a character whose `climbAngle` is under the ramp's pitch each match a drawn ramp of that shape, tick for tick.
#### What passes
- [ ] Hitscan, a projectile, splash, an NPC's contact strike and NPC sight each reach a target through a volume of each kind, and the host accepts a client's hit through one. The same setup with a drawn wall stops them all.
- [ ] A foot over a stair ramp plants on the tread below it. An enemy killed on a ramp comes to rest on the stairs.
- [ ] An item dropped facing a volume that stops players lands on the near side, or stays in hand when there is no room. Dropped on a stair ramp, it rests on a tread. Facing an `npcs` volume, it drops as if nothing were there.
#### Routes
- [ ] An enemy with a volume across its straight path walks round it, and reports its target unreachable when the volume closes the only way. Thin volumes count: one 1 unit thick, straight or diagonal to the grid, still closes the way. A `players` volume in the same place changes no route.
- [ ] Stairs with 24-unit rises and treads, too tall to step, carry no route. With a ramp volume over them, an enemy routes up and reaches the top. With the ramp marked `players`, it does not.
- [ ] Two cold bakes of a map with volumes are byte-identical, and a warm build after moving, adding or re-keying one equals a cold build.
#### Isolation and parity
- [ ] Appending volumes of all three kinds to a map changes no section but the new one and the navmesh; appending only `players` volumes leaves the navmesh alone too. A map with none compiles to the bytes it does today.
- [ ] A room sealed only by a volume still leaks.
- [ ] Two peers whose levels differ in a volume that stops players fail the level parity check, by shape and by key alike. A difference in `npcs` volumes alone passes.
- [ ] Client and host agree while a client runs into, along and up volumes under latency; reconcile adds no correction of its own.
- [ ] A malformed section refuses the level and names the fault: another version, an empty table, a `blocks` value outside its range, invalid convex shapes, truncation, trailing bytes.
#### Being seen
- [ ] The build warns when a player spawn or a teleport destination overlaps a volume that stops players, naming both, and stays quiet for an `npcs` volume there. Its summary counts volumes by kind.
#### Stairs
- [ ] On each of the four dev-map flights, up and down, walking and running, a player holds full speed and stays grounded, and its height never changes in one tick by more than the ramp's own slope explains, plus 3 cm at the ramp's ends. An enemy holds its speed too. The same check fails with the ramps removed.
- [ ] A capsule on a ramp one unit above the step edges moves as on the same ramp with no stairs, within 1 mm a tick, for 12/28, 16/24 and 16/32 flights.
#### Cost
- [ ] Measure and report: movement time per tick for a player and a 32-enemy crowd in a level with no volumes, and with 2,000; and the navmesh bake time each adds. A level with none makes no extra query.

### Manual
- [ ] The owner walks and runs the four stairways: the camera glides, and feet and enemies on them look right.
- [ ] In TrenchBroom, the class draws see-through and `blocks` offers its two values. In the engine, the overlay outlines each volume and tells the kinds apart.
- [ ] Two-machine co-op on the `campaign-test` stairs shows no rubber-banding.

## Path

- **Shape chosen:** a second collision mesh beside the drawn one, met only by queries that carry a body. Rival: tag triangles in the one mesh and reject them inside each cast. Rejection puts a filter in every shot and sight query of a level that has any volume, and one missed caller makes an invisible bullet-stop. Separate meshes fail safe. Keep each volume addressable in it, as E24's volumes are, so a later brief can switch one on and off.
- **First slice:** the runtime side with a hand-built volume, player only, on slope-following's substrate, with the ramp-over-stairs row. It tests the seam choice and the smoothness claim together.
- **Whom a query moves.** `CombinedCollisionWorld` already travels through `substrate`, `swept`, `ledge_probe`, `agent_motion` and the arrival checks. Carry the body kind there, defaulting to none, so shots and sight stay blind without edits. It is `Copy`, and some movement code rebuilds it from its parts (`agent_motion`, `teleport`): those must keep the kind.
- **Queries outside it:** `kinematic_mover/pin.rs` and `pin_escape.rs` (player, enemy or corpse, each by its own kind), `mover_push_is_blocked_by_static`, `capsule_static_placement_center` (enemies), `static_overlap`, and `resolve_drop_position`. Corpses share `agent_motion`'s `slide` through `settle_corpse`.
- **Inside a volume.** `SolidCells` answers for the drawn world. A volume needs its own test, from its planes. `postretro-collision` has a convex-leaf BVH to reuse or learn from.
- **Items.** `resolve_drop_position` casts straight down from a point ahead and never looks between. Check the span from the pawn to the spot against player-stopping volumes.
- **Navmesh.** The bake sees only upward triangles at cell centres, so a wall standing on an uncut floor is invisible to it. Remove spans by volume, before erosion; `MoverFootprints` tests a brush against a span's agent band. `merge_column` keeps the lowest walkable surface, so a ramp over treads needs the treads gone first. Fold only NPC-stopping volumes into `stage_key`.
- **Compiler.** Route the class out before the static set, as the environment volumes are. Put each dev-map entity last in its file, so no other section's entity index moves. Tests that pin `campaign-test` region counts may move with its navmesh.
- **Ramp shapes**, map units, foot to top along the step edges before the one-unit lift: `campaign-test` x 416→128, z 0→144, y 400–624; x -1088→-800, z 0→144, y 1840–2320; x -32→96, z 0→64, y 1968–2268. `reflection-probes-test` x 1000→1288, z 0→192, y 0–64. The first two pass through boxes that stand at the stairs' feet; leave those.
- **Overlay:** `nav_diagnostics.rs` is the pattern.
- **Files past 800 lines:** `parse.rs`, `navmesh_bake.rs`, `moving.rs`, `agent_motion/mod.rs`, `pin.rs`, `touch.rs`. Put new code and tests in their own files.
- **Docs:** `docs/level_design.md` (a section on keeping players in, stair ramps and how they play, and barrier height from flat ground and beside a ramp; the see-through table), `docs/map-agent-guide.md`, the changelog, the FGD and `editor_tag_gates.rs`. In `context/lib/`, at promotion: `movement.md` §1, `entity_model.md` §7, `build_pipeline.md` §Custom FGD, §PRL section IDs and §Navigation bake, `networking.md`, `index.md`.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| `blocking_volume` | `BlockingVolumeRecord` | `BlockingVolumes`, section 66 | n/a | n/a | `@SolidClass blocking_volume` |
| `blocks` | a two-bit audience mask | `u8`: bit 0 players, bit 1 NPCs | n/a | n/a | `blocks`: `"players"`, `"npcs"`; absent or blank = both |

## Wire format

`BlockingVolumes` (section 66; 63 to 65 are reserved by `E25--seamless-seam`, `see-through-surfaces` and `living-sky`). Mirrors `Teleporters` (id 55): little-endian, `u16` version `1`, `u32` record count. Each record, in map entity order: `u32` source entity, `u8` `blocks`, then the shared convex-leaf encoding (`u32` brush count; per brush, AABB min and max, `u32` plane count, each plane's normal and distance, all `f32`). Written only when the map has a volume; absent means none, and a count of 0 is malformed. A `blocks` of 0 or above 3 is malformed.

## Open questions

- Whether the loader rebuilds each volume's faces from its planes, or a query sweeps the planes directly. — **delegated**: the executor decides and reports it in the plan of record
