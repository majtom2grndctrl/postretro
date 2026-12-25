# movement--blocking-volumes

Brief · resumable · Epic 11 · reads: `context/lib/movement.md` §1 §4 §6, `context/lib/entity_model.md` §7, `context/lib/build_pipeline.md` §Custom FGD §Navigation bake §PRL section IDs, `context/lib/networking.md` §What gates, `context/lib/development_guide.md` §Workspace · read at f802b3cd

**Sequence:** needs no other brief. `movement--slope-following` and `see-through-surfaces` are in progress in the same collision, controller and navmesh files, so merge `main` first and fit what has landed. The second gives shot, sight and combined ray casts a stop rule; read its branch if it has not merged.

## Problem

Owner-requested capability (2026-12-23), for a need foreseen at level edges. A mapper cannot keep players out of a place without drawing a wall there: collision is built from visible triangles alone. When this is done, a mapper or an agent places an invisible brush that bodies treat as solid and nothing else notices. Players and enemies stay where the level wants them, and shots and sight pass as if it were not there.

## Decisions

Placement: the compiler records convex shapes and whom they stop. The engine decides which queries meet them. The map chooses where they go. The shapes live beside today's static mesh and move down to `postretro-collision` with it.

- **A brush entity, `blocking_volume`** (owner). Unreal uses this name for the same thing. It has no surface, so it joins the `*_volume` classes instead of going by texture, as glass and sky do. One entity may own several convex brushes; their textures mean nothing.
- **It stops everyone unless `blocks` narrows it** (owner). `players` or `npcs` names the one kind it stops; a missing or blank key means both. Any other value, or an entity with no brushes, fails the build and names the entity: a silent fallback would leave a hole the author cannot see.
- **To a body it stops, it is a static wall of that shape.** Every way a body moves or is placed obeys it, and its inside counts as solid. A body can stand on it, so a barrier must top what a player can jump. A mover's rider is the exception, as at a drawn wall today: carry is not swept, so a mover can take its rider through.
- **It never offers a ledge to vault onto.** Vaults start on their own in the air, so a low barrier would otherwise lift players over itself.
- **It holds a downed body, and lets a dead one through** (owner, 2026-12-23). A downed enemy can get up again, and one that had sunk into a volume would be stuck there. A body is dead once its death settles (`entity_model.md` §7c, Settling), so one that goes down on the killing hit never starts to sink. Gibs pass too, when they exist. A mod that raises a corpse inside a volume leaves it stuck; the docs say to use `down` for bodies that get up.
- **Everything that is not a body passes.** Shots, splash, NPC contact strikes, sight, light and sound meet only what is drawn.
- **A dropped item never lands past anything that stops players, drawn or not.** With no spot on the near side it stays in hand, as it does today where no floor is found. Otherwise a player throws a weapon out of reach for good. Thin drawn walls have this fault today. The lift deck underfoot does not count: a drop on a lift works as it does now.
- **NPC routes go round it.** `build_pipeline.md` §Navigation bake promises never to mark walkable what collision rejects, so ground inside a volume that stops NPCs is not walkable. Enemies on the ground find no route over its own top, but drawn ground above it keeps its routes, such as a walkway over a barrier (owner, 2026-12-23). The rule binds ground routes only: a flying enemy, when one exists, may cross above. A `players` volume leaves the navmesh alone.
- **It is not world geometry.** It never seals a leak, shapes cells or portals, casts or receives light, or draws.
- **Peers must hold the same ones.** Clients predict against volumes that stop players, so a peer with different ones is refused, as for any level mismatch. `npcs` volumes do not count: only the host moves NPCs.
- **The author can see them and hear about mistakes.** A dev-tools overlay outlines each volume, told apart by whom it stops. The build warns when a player spawn or a teleporter's arrival point sits inside a volume that stops players. An arrival is tested at its point alone, because the compiler does not know the player's size. A player spawn is tested from its feet up to its placed point, so a knee-high volume counts (owner, 2026-12-24). The build also warns when a mover's path crosses any volume (owner, 2026-12-23), since the mover can carry riders through. The engine warns when it places an enemy inside a volume that stops it (owner, 2026-12-24): the enemy is stuck there for good, and the compiler knows neither which classes are enemies nor their size.
- **A small dev map shows the three kinds**, so the owner and later work have a place to try them.
- **Non-goals.** Invisible ramps over stairs (owner, 2026-12-23): the engine should smooth stairs itself, by easing the camera, before it asks modders to add ramps (roadmap, Epic 11). Barriers in the existing dev maps: none has a known way out. Volumes that ride a mover, or switch on and off in play: both need state on the wire, and no map asks for them yet.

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
- [ ] `blocks "player"`, `blocks "all"` and a `blocking_volume` with no brushes each fail the build, naming the entity and its position. One with neither brushes nor an origin is named by its place in the file.
#### As a wall
- [ ] A boundary of volumes around an open floor holds a player who runs, dashes, jumps, slides, vaults and is knocked into it, at corners and where two volumes meet. An enemy knocked or leaping into such a boundary is held too.
- [ ] A player pushing into a volume of vault height, on the ground and in the air, does not vault onto it, and vaults onto a drawn block of the same shape. A volume on top of a drawn block refuses the vault onto that block; an `npcs` volume there permits it.
- [ ] A player who lands on a volume's flat top stands on it. A crouched player under a volume cannot stand up, and can once it is removed.
- [ ] A teleport and a seam arrival into a volume that stops players resolve as one into a wall does. The same arrivals into an `npcs` volume succeed.
- [ ] A mover that pushes a player against a volume, or carries one into it, responds as it does with a static wall there. With an `npcs` volume there, it moves the player through. An enemy gets the same answers with the two kinds swapped.
- [ ] An enemy downed on top of a volume that stops it stays there. When it gets up it is clear of the volume, and walks off a top narrow enough to reach the floor's routes from. This holds when the killing hit itself downs it.
- [ ] An enemy killed for good on top of a volume falls through to the drawn floor, from the tick after its death settles, whether or not it declares life states. A dead body never counts as pinned against a volume; a downed one does, for a mover that crushes.
- [ ] In every row here, no body ends a tick deeper in a volume that stops it than the shipped overlap limit allows.
#### What passes
- [ ] Hitscan, a projectile, splash, an NPC's contact strike and NPC sight each reach a target through a volume of each kind, and the host accepts a client's hit through one. The same setup with a drawn wall stops them all.
- [ ] An item dropped facing a volume that stops players, a thin drawn wall or a closed door, lands on the near side, or stays in hand when there is no room. An item dropped over a pit that such a volume covers does not land in the pit. Facing an `npcs` volume, it drops as if nothing were there. A drop on a lift lands where it does today.
- [ ] A held enemy dropped facing a volume that stops NPCs lands clear of it, or stays in hand.
#### Routes
- [ ] An enemy with a volume across its straight path walks round it, and reports its target unreachable when the volume closes the only way. A volume 1 unit thick still closes the way, straight or diagonal to the grid. One hung too low for an enemy to walk under closes the way too; one hung higher does not. A `players` volume in the same place changes no route.
- [ ] A thin volume that stops NPCs, standing between a lift and its landing, leaves no route across, as a drawn wall there does. Marked `players`, it changes nothing.
- [ ] No ground route uses a volume's own top, even one low enough to step onto. A drawn walkway above a volume, or a drawn floor resting on its top, keeps the routes it has without the volume.
- [ ] Two cold bakes of a map with volumes are byte-identical, and a warm build after moving, adding or re-keying one equals a cold build.
#### Isolation and parity
- [ ] Appending volumes of all three kinds to a map changes no section but the new one and the navmesh; appending only `players` volumes leaves the navmesh alone too. A map with none compiles to the bytes it does today.
- [ ] A room sealed only by a volume still leaks.
- [ ] Two peers whose levels differ in a volume that stops players fail the level parity check, by shape, or by a key that changes whether it stops players. A volume that stops everyone in one and `players` in the other passes. A difference in `npcs` volumes alone passes, when every other entity keeps its place in the file.
- [ ] Client and host agree while a client runs into and along volumes under latency; reconcile adds no correction of its own.
- [ ] Each fault the wire format names refuses the level and says which it was, as do invalid convex shapes, truncation and trailing bytes.
#### Being seen
- [ ] The build warns when a player spawn or a classic teleporter's arrival point sits inside a volume that stops players, naming both. A volume that reaches only the feet of a player spawn counts. It stays quiet for a spawn standing on a volume's top, for an `npcs` volume there, for a seamless teleporter's landmarks, and for a destination no teleporter delivers to.
- [ ] The build warns when a mover's path crosses a volume, naming both, and stays quiet when the path ends flush against one.
- [ ] The engine warns once when it places an enemy, from the map or from a spawner, inside a volume that stops NPCs, naming the enemy and the place. It stays quiet for an enemy standing on a volume's top and for a `players` volume.
#### Cost
- [ ] Measure and report: movement time per tick for a player and a 32-enemy crowd in a level with no volumes, and with 2,000; and the navmesh bake time each adds. A level with none builds no second collision shape.

### Manual
- [ ] In the dev map, the owner runs, dashes, jumps and vaults at each barrier and cannot get past the ones that stop players, shoots through all of them, and watches an enemy go round.
- [ ] In TrenchBroom, the class draws see-through and `blocks` offers its two values. In the engine, the overlay outlines each volume and tells the kinds apart.
- [ ] Two-machine co-op in the dev map shows no rubber-banding against a barrier.

## Path

- **Shape chosen:** a second collision mesh beside the drawn one, met only by queries that carry a body. Rival: mark volume triangles in the one mesh and pass them by `StopRule`, which `see-through-surfaces` adds in `collision/surfaces.rs`. But its capsule casts take no rule, and its `EveryClass` serves foot probes and movement alike, so volumes would leak into the first.
- **First slice:** the runtime side with a hand-built volume, player only: the boundary row, and hitscan through it. It tests the seam choice.
- **Which body a query is for.** `CombinedCollisionWorld` already travels through `substrate`, `swept`, `ledge_probe`, `agent_motion` and the arrival checks. Carry the body kind there as a required argument, as `StopRule` is, with a value for no body. A default would turn a missed movement query into a silent hole in a barrier. Some movement code rebuilds the world from its parts (`agent_motion`, `teleport`): those must pass the kind on.
- **Queries outside it:** `kinematic_mover/pin.rs` and `pin_escape.rs`, `mover_push_is_blocked_by_static`, `capsule_static_placement_center` (enemies), `static_overlap`, and `resolve_drop_position`.
- **Dead or downed.** `is_quiescent` covers both, and `settle_corpse` and the pin test read it. Split them by the death sweep's own rule, not by health.
- **Vault.** `probe_ledge` takes its top from a down ray whose hit already names a `CollisionSource`; refuse a top that is a volume.
- **Inside a volume.** `SolidCells` answers for the drawn world. A volume needs its own test, from its planes. `postretro-collision` has a convex-leaf BVH to reuse or learn from.
- **Items.** `resolve_drop_position` casts straight down from a point ahead and never looks between. Check the span from the pawn to that point against drawn walls, movers and volumes that stop players, and the fall below it against those volumes. A dropped enemy is a body, so its spot must clear volumes that stop NPCs.
- **Navmesh.** The bake sees only upward triangles at cell centres, so a wall standing on an uncut floor is invisible to it. Remove spans by volume, before erosion, and only those whose body space the volume enters, so a drawn floor above it stays; `MoverFootprints` has the brush-against-span test, but its band starts a step above the floor. Start this one at the floor, so a low volume counts and one flush with the floor does not. Lift links ask only the drawn triangles whether a wall stands between deck and landing (`wall_between` in `mover_links.rs`): give it the volumes too, and probe from the floor for them. Fold only NPC-stopping volumes into `stage_key`.
- **Compiler.** Route the class out before the static set, as the environment volumes are. Do not store the entity's file index, as `Teleporters` does: the digest would then count it, and nothing reads it.
- **Parity:** `level_content_digest`; fold the shape, not the key.
- **Dev map:** `vault-test.map` and its README are the pattern. **Overlay:** `nav_diagnostics.rs` is.
- **Files past 800 lines:** `parse.rs`, `navmesh_bake.rs`, `moving.rs`, `agent_motion/mod.rs`, `pin.rs`, `touch.rs`. Put new code and tests in their own files.
- **Docs:** `docs/level_design.md` (a section on keeping players in, which says to run a barrier to the ceiling or well above jump height, to keep movers out of one, and to use `down` for bodies that get up; the see-through table), `docs/map-agent-guide.md`, the changelog, the FGD and `editor_tag_gates.rs`. In `context/lib/`, at promotion: `movement.md` §1 and §4 Vault, `entity_model.md` §7, `build_pipeline.md` §Custom FGD, §PRL section IDs and §Navigation bake, `networking.md`, `index.md`.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| `blocking_volume` | `BlockingVolumeRecord` | `BlockingVolumes`, section 66 | n/a | n/a | `@SolidClass blocking_volume` |
| `blocks` | a two-bit audience mask | `u8`: bit 0 players, bit 1 NPCs | n/a | n/a | `blocks`: `"players"`, `"npcs"`; absent or blank = both |

## Wire format

`BlockingVolumes` (section 66; 63 to 65 are reserved by `E25--seamless-seam`, `see-through-surfaces` and `living-sky`). Laid out as `Teleporters` (id 55) is: little-endian, `u16` version `1`, `u32` record count. Each record, in map entity order: `u8` `blocks`, then the shared convex-leaf encoding (`u32` brush count; per brush, AABB min and max, `u32` plane count, each plane's normal and distance, all `f32`). Written only when the map has a volume; absent means none. Malformed: another version, a record count of 0, a `blocks` of 0 or above 3.

## Open questions

- Whether the loader rebuilds each volume's faces from its planes, or a query sweeps the planes directly. — **delegated**: the executor decides and reports it in the plan of record
