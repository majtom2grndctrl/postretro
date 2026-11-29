# occluder-tier-section-scoring: research

Derivation behind `index.md`. Source read at 98bf63de6; the partition, portal and visibility code is unchanged between the experiment's base (4a94da885) and that commit.

## Cause

`select_occluder_splitter` (`partition/brush_bsp/occluder_tier.rs`) builds two sets from a region's candidate brushes:

- the occluder-rank planes: every plane of a brush that occludes alone, and each flagged plane of a section member (`TierRole::occluder_rank`);
- the brushes `best_plane` counts for spanning and balance: those whose role is `TierRole::Occluder`, and no others.

The second set predates clusters. Task 4 of `done/occluder-first-partition` (74ac198d8) gave section members occluder-rank planes; task 9b (89beea19c) rewrote the function and kept the counted set as it was. The predecessor's Decisions do not mention the counted set, and a search of its plan and research for the score finds no choice to leave members uncounted. The prism and door ranks in the same function count every candidate.

`OccluderClassification::occluder_flags` already names the wider set: a brush any of whose planes split inside the tier. Its comment treats a member with no flagged plane as an exempt brush.

A plane's score is `spanning × SPLIT_PENALTY + |front − back| × IMBALANCE_PENALTY`, less a slice-area credit of at most `CROSS_SECTION_WEIGHT`, which is eight spanning brushes' worth. A plane through a wall of members spans none of the counted brushes, so nothing weighs against it.

## Experiment

Local branch `exp/occluder-granularity`, commit dc434d3c2, never merged: log-only `[EXP]` lines and `PR_EXP_*` environment switches in prl-build; with no switch set the bake matches main byte for byte. Each run stopped after the runtime-cells stage. Logs and run scripts live outside this repo, beside the first game's project.

Two levels from that project, each compiled in three cuttings of the same solids:

| Cutting | Meaning |
|---|---|
| base | as authored |
| tex | after `postretro-tool map merge-brushes`, which merges only where textures allow |
| geo | merged on geometry alone, ignoring textures; a measurement input, not a map anyone ships |

Switches, by the run-name suffix the logs use:

| Suffix | Switch | Effect |
|---|---|---|
| `call` | `PR_EXP_COUNT=all` | The occluder-rank score counts section members holding a flagged plane as well as brushes that occlude alone. This brief's change. |
| `fromgeo` | `PR_EXP_ROLES_FROM=<geo roles>` | Replaces every role with a transplant of the geo cutting's: a brush takes, as section-member flags, its planes lying on an occluder-rank plane of a geo brush whose box holds it, and counts in the score when that geo brush occluded alone. |
| `self` | `PR_EXP_ROLES_FROM=<own roles>` | The transplant applied to the cutting it came from: its control. |
| `secx` | `PR_EXP_SECTIONS=exempt` | No cluster section occludes. |
| `face` | `PR_EXP_SECTIONS=face_only` | A section flags its bounding face only, never its box's edge faces. |
| `alonex` | `PR_EXP_ALONE=exempt` | Brushes that occlude alone turn exempt; no shadow prisms. |
| `none` | `alonex` and `secx` together | Nothing occludes. |
| `noprism` | `PR_EXP_PRISMS=off` | No shadow prisms. |
| `utier` | `PR_EXP_UNION=tier` | A tier region the union of its candidate brushes fills closes as a tier leaf. |
| `ufull` | `PR_EXP_UNION=full` | As `utier`, and that region is one solid leaf below the tier. |

Showcase map (the first game's level, not `stress-warren-showcase.map`):

| Run | Interior cells | Runtime portals | Tier nodes on section planes | Cap nodes |
|---|---|---|---|---|
| base | 5,244 | 13,693 | 4,559 | 1,733 |
| base + `call` | 2,584 | 6,677 | 2,172 | 441 |
| tex | 2,933 | 7,890 | 899 | 921 |
| tex + `call` | 2,293 | 6,212 | 604 | 734 |
| geo | 2,516 | 6,260 | 845 | 638 |
| geo + `call` | 2,277 | 5,971 | 650 | 699 |
| base + `fromgeo` | 2,392 | 6,655 | | |
| base + `fromgeo` + `call` | 2,104 | 5,905 | | |
| geo + `self` | 2,763 | 6,945 | | |
| base + `secx` | 3,208 | 8,455 | | |
| base + `face` | 3,954 | 10,349 | | |
| base + `alonex` | 5,480 | 13,317 | | |
| base + `noprism` | 4,798 | 12,178 | | |
| base + `utier`, base + `ufull` | 5,244 | 13,693 | | |
| base + `none` | 1 | 0 | | |

Second level: base 64 cells and 150 portals; base + `call` 41 and 104; geo 40 and 94.

Classification of the showcase as authored: 6,606 brushes; 366 occlude alone; 123 occluding sections hold 1,890 members, 1,849 of them with a flagged plane. `call` changes no verdict, cluster, section or prism: the classification and prism log lines match between base and base + `call`.

## Reading

- **Spread.** Base over geo is 2.08× in cells today and 1.13× with `call`. The partition's dependence on brush cutting is mostly the score's blind spot, not the classifier's verdicts.
- **After merge-brushes.** On the tex cutting `call` still removes 22% of cells and 21% of portals. An author who merges gets a fifth, not a half.
- **Merged-solid classification.** `fromgeo` with `call` reaches 2,104, 19% under `call` alone. Its control moves the geo cutting 2,516 → 2,763, 10% the other way, so the transplant itself perturbs the result by about half the gain it shows. Not a clean measurement of classifying merged solids.
- **`none` is the warning.** One cell and no portals is the cheapest walk and draws the whole level. Cell and portal counts are a proxy; the claim needs walk work and drawn geometry per pose.
- **`face`, `noprism`, `secx`** remove boundaries the predecessor placed for its behind-the-wall and facade rows. Their counts say nothing about occlusion kept.
- **Union closure** moves solid cells only (21,091 → 14,707 under `ufull`); no interior cell or portal changes.

Frame cost. The merge-brushes measurement on the same level, by camera-route playback with CPU stage timing: CPU frame work 7.32 → 6.15 ms for portals 13,693 → 7,890. The requesting session reports that level GPU-bound after a later fog change, about 12.8 ms GPU against 7.1 ms CPU. Neither figure is in this repo.

## Proof instruments

- **World-pose sweeps** (`crates/postretro/src/session/lightmap_residency/walk_measurement/world_poses/`; commands in `done/occluder-first-partition/measurement/world-poses/README.md`). Ignored tests in the `postretro` bin, no window or GPU. They pair two builds by world pose, never by cell id, which a partition change requires. Per pose: portals tested and accepted, drawn and reached cells, faces and frustum-kept triangles in drawn cells, drawn lightmap blocks and texel area, SH clusters, id-51 misses. Pass/fail: the ray-grid guard (no new drawn miss, no step-cap trip) and the bake-gap replay. `world_poses_structure` gives per-map counts.
- **Camera-route playback** (`docs/camera-routes.md`; `done/camera-path-playback`). Windowed; per-frame report with `POSTRETRO_CPU_TIMING=1` and `POSTRETRO_GPU_TIMING=1`. The only frame-time instrument.
- **Portal-walk benchmark** (roadmap, Epic 20, not drafted). Adds a bundle-shipped command and JSON for Epic 26's compile feedback. Its per-pose counts are the ones the world-pose sweep already reports through the engine's own walk.

## Predecessor rows that bind

`done/occluder-first-partition` carries no IP or patent notes and no `ip-check.md`; its R-ids are pin-table rows. Those this change can disturb, all standing compiler tests: R4 (a pillar on tiles and a lamp on a facade add no portal of their own), R6 (brush order changes no classification), R13, R23 and R26 (strip facades bound cells), R8 and R17 (a door in an exempt wall), R27 and R29 (hinted fixtures), and the classification table's rule that an exempt brush leaves the room's cells and portals as without it.

## Not verified

- No committed map was compiled for this draft. Whether any in-repo map changes materially is unknown; `stress-street.map` holds strip facades and is the likeliest.
- That the cut-wall fixture fails on the pre-change build. It is designed to: the crossing plane has the larger slice and spans no counted bay, so it should split the hall before the wall's face does and bound cells behind the wall. With the bays counted, the wall's face should split first, and the region behind it no longer holds the second occluder, so its plane is no candidate there. The first slice confirms both halves.
- Whether the world-pose harness loads a PRL from a project root outside the repo.
- The frame-time figures above.

## Review record

Solo first round by the drafter, 2026-11-28. Not the fresh-context reviews the skills call for; the owner or a later session should run those before promotion.

- **Direction (validate-plan lens): *Direction sound*.** Cause, not symptom; compiler-side and automatic, as the predecessor placed it; nothing foreclosed; undone by reverting one filter and rebaking. It borders *Not a brief*: the code is one filter, and the brief earns its place as the proof protocol. Load-bearing lock: the runtime portal walk with no baked PVS; with a PVS, portal count would be compile cost only. Strongest rival reached from Problem and Acceptance alone: classify merged solids, held as a non-goal.
- **Detail (review-brief lenses), one round.** Premise: every Decision premise holds against source. Rows: the first-split row could not be asserted (the hall's own planes compete for the first split) and became a point-location row; a permit row whose outcome source could not settle was dropped for a standing guard; the exempt-brush row was restated so that a wrong count would fail it; the showcase count row now compares against the prototype binary, since that map is live content. Subtract: the frame-time bullet folded into the gating Decision; a member-without-box-plane clause moved from Decisions to Path.
