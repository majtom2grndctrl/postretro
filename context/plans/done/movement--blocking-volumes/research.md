# Research — movement--blocking-volumes

Source read at f802b3cd.

## Collision today

- `CollisionWorld::from_level` builds one parry mesh from every triangle of static geometry, and `SolidCells` answers point-in-solid from the cell tree. Host, client prediction and reconcile replay share that type.
- Nothing invisible is solid. No texture name changes how a face behaves, and brush entities are either static geometry, movers, or non-solid volumes.
- `resolve_drop_position` casts down from a point up to 1.25 m ahead and never looks between, so by reading, a weapon can land behind a thin drawn wall. Not run.
- `cast_ray_parry` serves movement, shots, sight, foot probes and item drops, so what a query is for must come from its caller.
- E24 listed clip volumes as a later step, after convex mover collision and mesh cleanup (`done/E24--water-and-environment-volumes/research.md` §Substrate direction), with "the section stores convex volumes, never brushes". This brief needs neither earlier step.

| Query | Meets a volume that stops |
|---|---|
| Player slide, step, ground probe, ledge probe, resize, teleport, seam and spawn arrival | players |
| Enemy slide, leap, knockback, combat-slot placement, a downed enemy settling | NPCs |
| Mover pin, push and escape | the kind of body pushed; a dead one, none |
| Item drop | players, as drawn walls and movers do |
| Hitscan, projectile, splash, contact strike, host hit check, NPC sight, foot probe, dead body, gib | none |

## Body state

- To movement, a corpse is any quiescent agent (`is_quiescent`), a `down` one included. `combat-lifecycle.ts` returns a downed zombie to `alive` after 3 s.
- Nothing frees an agent embedded in static collision, and the overlap check skips a tick that starts overlapping. So a body that sank into a volume and got up would stay stuck, unreported.
- `entity_model.md` §7c already splits them: a death settles at the death sweep, a down state landing earlier in the tick cancels it, and a body with states is dead only in a corpse state.
- Dead player pawns are not corpses in this sense (`movement.md` §6).

## File position in the digest

`parse.rs` numbers every source entity. Environment volumes and teleporters store that number and `level_content_digest` hashes it, so inserting any entity above one of them changes the digest. That holds for every class today.

## Names in other engines

- Unreal: Blocking Volume, an invisible brush that stops actors.
- Source: brushes textured Clip (everyone), Player Clip or NPC Clip. The same three audiences, with everyone as the plain case.
- Godot: no built-in name found; the func_godot plugin uses a Clip texture. Unity: nothing found.

## Alternatives weighed

- **A reserved `clip` texture on world brushes.** Familiar to Quake mappers, and it works inside a mover's brushes. It reserves texture names, needs one per audience, needs a rule for a brush with mixed sides, and every static-world stage must learn to skip it. "Clip" also already means animation clips and a `postretro map` verb.
- **Players only.** An enemy knocked through a boundary would then stand where no player can follow.
- **Every body obeys, dead ones too.** One rule and no split by life state, but a corpse would lie on an invisible top. The owner chose the split (2026-12-23).

## Stair ramps, dropped

The first draft also laid invisible ramps over dev-map stairs. The owner dropped them (2026-12-23) in favour of engine-side smoothing. What that work found, for whoever takes stairs up:

- No camera step smoothing exists: the eye jumps about 0.4 m at a 16-unit riser.
- Foot planting ignores ground more than 0.15 m below the animated foot (`PLANT_BLEND_BAND`), a pinned and accepted limit. The probe itself reaches 0.5 m. Nothing lowers the hips.
- `emit_arena` in `tools/gen_stress_map.py` centres its staircase under the mezzanine's -Y rim, so the upper steps run into the slab. Seven committed maps carry that staircase; three of them climb higher than today's generator would, by arithmetic, not by a run.
