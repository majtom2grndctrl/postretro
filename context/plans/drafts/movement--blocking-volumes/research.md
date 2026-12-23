# Research — movement--blocking-volumes

Source read at f802b3cd.

## Collision today

- `CollisionWorld::from_level` builds one parry mesh from every triangle of static geometry, and `SolidCells` answers point-in-solid from the cell tree. Host, client prediction and reconcile replay share that type.
- Nothing invisible is solid. No texture name changes how a face behaves, and brush entities are either static geometry, movers, or non-solid volumes.
- `cast_ray_parry` serves movement, shots, sight, foot probes and item drops, so what a query is for must come from its caller.
- E24 listed clip volumes as a later step (`done/E24--water-and-environment-volumes/research.md` §Substrate direction), with "the section stores convex volumes, never brushes".

| Query | Meets a volume that stops |
|---|---|
| Player slide, step, ground probe, ledge probe, resize, teleport, seam and spawn arrival | players |
| Enemy slide, leap, knockback, combat-slot placement | NPCs |
| Mover pin, push and escape | the kind of body pushed; a corpse, none |
| Item drop | players, between pawn and spot only |
| Hitscan, projectile, splash, contact strike, host hit check, NPC sight, foot probe, corpse | none |

## Stair ramps, prototyped

A throwaway test in `crates/physics` ran the shipped substrate over a ramp alone and over the same ramp laid on stairs, 240 ticks at walk and run, up and down. Figures are the largest distance between the two runs.

| Flight (rise/tread, units) | Flush with the step edges | One unit above |
|---|---|---|
| 16/32 | 4 mm | 0 |
| 16/24 | 6 mm | 0 |
| 12/28 | 163 mm | 0 |
| 16/16 | 1.48 m | 0 |

- Casts along the slope at run speed never touched a step edge on the first three flights, flush or raised.
- Flush, a contact now and then lands in the skin band and costs a little speed. One unit clears it.
- The shipped substrate crawls up ramps, so these runs climbed at about 1.2 m/s. They prove that stairs under a ramp change nothing, not that the ramp is fast; slope-following supplies that.

## How ramped stairs play

Computed from the dev player's tuning at 20 m/s² gravity, slopes as `movement--slope-following` defines them. Not run.

| | Bare stairs | Ramp, 26.6° | Ramp, 33.7° |
|---|---|---|---|
| Peak of a running jump uphill, `climbJumpCap` at its default | 1.2 m | 3.8 m | 4.7 m |
| Slide acceleration downhill, after drag | none from the slope | about 90 m/s² | about 105 m/s² |

- `climbJumpCap` bounds the first row; `slopeAssist` 12 gives the second.
- Default characters climb both pitches at full speed.
- The dev player vaults on its own in the air, up to 1.6 m above the feet. A barrier near flat ground must therefore top about 2.8 m, and one beside a ramped stairway about 6.3 m above the launch point.

## Dev-map stairways

Found by a script over world and group brushes: straight flights of three or more steps along an axis. Curved or diagonal stairs would be missed.

| Map | Flights | Rise/tread | Pitch |
|---|---|---|---|
| `campaign-test` | 3 | 16/32 | 26.6° |
| `reflection-probes-test` | 1 | 16/24 | 33.7° |
| `stress-env-volumes`, its baseline, `stress-warren-hallway-inspection`, its mini | 1 each | 12/28 | 23.2° |
| `stress-warren-mini`, its glossy copy, `stress-warren-showcase` | 1 each | 12/28 | 23.2° |

- Two `campaign-test` flights end one riser below their landing, so the ramp's last edge is the landing's own.
- **Generated flights.** `emit_arena` centres the staircase under the mezzanine's -Y rim, 384 units deep, so the upper steps run into the slab. The maps from `gen_stress_map.py` hold the main performance baselines. The last row's maps climb 384 units where today's generator would climb about 324, so a regenerate may change more than the stairs. Not run.

## Names in other engines

- Unreal: Blocking Volume, an invisible brush that stops actors. An Epic tutorial for UDK uses one as an invisible staircase, and shots pass it.
- Source: brushes textured Clip (everyone), Player Clip or NPC Clip. The same three audiences, with everyone as the plain case.
- Godot: no built-in name found; the func_godot plugin uses a Clip texture. Unity: nothing found.

## Alternatives weighed

- **A reserved `clip` texture on world brushes.** Familiar to Quake mappers, and it works inside a mover's brushes. It reserves texture names, needs one per audience, needs a rule for a brush with mixed sides, and every static-world stage must learn to skip it.
- **Players only.** The first wording of the request. An enemy knocked through a boundary would then stand where no player can follow.
- **Camera smoothing on step-up** instead of ramps. It would cover every stairway with no authoring, and leaves jumps, slides and `climbAngle` alone. But the body still hops for other players, and enemies gain nothing. The owner chose ramps knowing this (2026-12-23). The two can coexist.
