# faces-impact

M2: face re-bake impact per map, phase 3 (fb7e19813, pre-faces) → phase 4 (4fd125b32, faces per brush side and pre-collapse pocket, `TRACER_EPOCH` 8). Dev profile, single runs, quiet machine.

Sources:
- **Face counts, oversize cuts, ownership drops, watertight odd spans, coplanar conflicts, the SH grid and the lightmap stage's predicted peak** come from `--verbose` cold builds into an empty cache (`measure.sh --m3`). Extracted = `Total faces (after brush-side extraction)`; drawn = the geometry section's `Faces:` before atlas preparation; oversize cuts = atlas preparation's `cut N oversize lightmap face(s)` line (absent = 0). Ownership drops count the `[ShadowmaskAtlas]` drop lines (face or pre-cut face; warn in phase 3, info in phase 4).
- **Peak working set**: the lightmap stage's predicted peak (`--verbose`), the sampled process RSS inside the Lightmap Bake span (once a second), and the process peak RSS (`/usr/bin/time`).
- **Derived probe moves** are compared at grid level: the SH base volume's grid, total, valid and invalid probe counts and mean probe depth (`OctahedralShVolume:` line, `--verbose`). A per-probe validity diff would need a PRL section reader and was not built, so a changed valid count bounds the moved probes from below; equal counts rule out net moves, not swaps.
- **Shadowmask layers re-baked through shared cut faces** come from the M1 light and brush builds: the cut-group debug lines (`memo hit, re-baked with its cut group`), logged from phase 4 on. With no oversize cut there are no cut faces, so the count is 0 by construction.

## Findings

- **Faces fall on every map**, because extraction now emits one face per brush side and pre-collapse pocket.
  - Extracted faces fall 9–43%: street −9%, the hallway −21%, e24 −24%, crates −24%, the showcase −39%, campaign −43%.
  - Drawn faces fall 8–18%.
  - Extracted now equals drawn on every map; phase 3 dropped 1–31% of its extracted faces before drawing.
- **The lightmap texel area barely moves:** −0.3% to −2.5%, and blocks are unchanged. Per map, texels phase 3 → phase 4 (from the `Lightmap:` line):

  | map | texels |
  |---|---|
  | e24 | 17.36 → 17.26 M |
  | campaign | 38.17 → 38.01 M |
  | street | 101.56 → 101.00 M |
  | crates | 469.0 → 467.4 M |
  | hallway | 648.9 → 645.0 M |
  | showcase | 35.11 → 34.21 M |

- **Cold Lightmap Bake still rises on campaign (+6–10%) and street (+7–8%).** Both phase 4 runs show it, M1 and the verbose cold build:
  - street 46.56 → 50.40 s (M1), 47.04 → 50.19 s (verbose);
  - campaign 4.48 → 4.74 s and 4.29 → 4.72 s.

  On fewer texels this is a per-texel cost. Its cause was not investigated, since measuring doesn't tune. Elsewhere Lightmap Bake moves −3% to +5%: crates −2 to −3%, hallway +1.1%, the showcase +1.6%, e24 +2–5%.
- **No map has an oversize face**, so nothing is cut. With no cut faces, no shadowmask layer re-bakes through a shared cut face on any light or brush edit: 0 everywhere, from the cut-group debug lines.
- **Ownership drops are unchanged:** street keeps its 5 drops (the same lights, now on renumbered faces) and every other map has 0. Phase 4 logs them at info.
- **Watertight odd spans** (a parity diagnostic; every coverage proof, both phases, proves every edge):
  - fall on campaign (13 → 6), street (6 → 2) and the showcase (1,028 → 691);
  - **rise on the hallway, 28 → 372**, the one geometry figure that got worse. The sample spans sit near brushes 939, 1245 and 1246.
  - **Investigated, benign.** The parity key (direction quantum 1e-6, anchor 1e-4 m, `partition/manifold.rs::check_watertight`) splits coincident edges at the 19 rotated pillars' floor and ceiling contacts. The pillars' raw source corners carry f32 plane-intersection noise of a few µm, so their edge directions differ from the burying subtraction's exact cut by about 2.6e-6. Phase 3's hull rebuild snapped each face onto its own plane, which moved the split keys to the pillars' top edges and corners instead. With the pillars made axis-aligned or removed, both phases report 0. The gap sits far inside the coverage proof's 100 µm weld, which proves every edge in both phases.
- **Coplanar conflicts** fall on campaign (2 → 0) and the hallway (324 → 283). The mismatched-texture warnings follow (324 → 283).
- **Derived probes don't move on any map:** grid, valid and invalid counts and mean and max depth are identical in both phases. No probe's validity changed net. Equal swaps, one probe turning valid while another turns invalid, would not show here; a per-probe diff (not built) would settle that.
- **Peak working set:**
  - the lightmap stage's predicted peak rises at most 68 MiB (campaign 2,379 → 2,447);
  - sampled RSS in Lightmap Bake moves −3% to +1%;
  - process peak RSS moves within ±1.5% except the hallway, 8,364 → 8,763 MiB (+4.8%). Its largest sampled stage peak is in Direct SH Bake (7,704 → 7,754 MiB), not the lightmap stage.
- **Edits:**
  - Light edits miss fewer lightmap layers on e24 (5 → 4), campaign (5 → 3) and street (8 → 6). Warren goes 3 → 4 of a larger atlas (202 → 211 layers).
  - The warren brush edit misses 106 → 133 layers after the repack (202 → 214 layers), which costs Lightmap Bake +2.9 s and ShadowmaskAtlas +1.4 s. The brush Total rises 62.45 → 67.53 s, under its 78.1 s ceiling.
  - The showcase brush edit no longer grows the atlas (12 → 11 layers, as cold).

## Faces and geometry

| map | faces extracted | faces drawn | oversize faces cut (sub-faces) | watertight odd spans | coplanar conflicts | ownership drops (cold) |
|---|---|---|---|---|---|---|
| e24-environment-test | 497 → 379 | 428 → 379 | 0 (0) → 0 (0) | 0 → 0 | 0 → 0 | 0 → 0 |
| campaign-test | 1,352 → 772 | 929 → 772 | 0 (0) → 0 (0) | 13 → 6 | 2 → 0 | 0 → 0 |
| stress-street | 9,373 → 8,493 | 9,256 → 8,493 | 0 (0) → 0 (0) | 6 → 2 | 0 → 0 | 5 → 5 |
| stress-warren-crates | 7,000 → 5,333 | 6,446 → 5,333 | 0 (0) → 0 (0) | 0 → 0 | 0 → 0 | 0 → 0 |
| stress-warren-hallway-inspection | 13,165 → 10,457 | 12,015 → 10,457 | 0 (0) → 0 (0) | 28 → 372 | 324 → 283 | 0 → 0 |
| adjacent-game showcase | 33,077 → 20,109 | 24,657 → 20,109 | 0 (0) → 0 (0) | 1,028 → 691 | 1 → 1 | 0 → 0 |

Watertight odd spans read 0 where the build logged a closed world (`--verbose`).

## Derived probes (SH base volume)

| map | grid | probes | valid | invalid | Δ valid | mean / max probe depth E[d] |
|---|---|---|---|---|---|---|
| e24-environment-test | 29×18×69 → 29×18×69 | 36,018 → 36,018 | 23,318 → 23,318 | 12,700 → 12,700 | +0 (+0.00%) | 6.92 / 12.33 m → 6.92 / 12.33 m |
| campaign-test | 77×49×115 → 77×49×115 | 433,895 → 433,895 | 62,079 → 62,079 | 371,816 → 371,816 | +0 (+0.00%) | 9.39 / 16.25 m → 9.39 / 16.25 m |
| stress-street | 89×35×145 → 89×35×145 | 451,675 → 451,675 | 239,802 → 239,802 | 211,873 → 211,873 | +0 (+0.00%) | 15.91 / 27.11 m → 15.91 / 27.11 m |
| stress-warren-crates | 191×29×224 → 191×29×224 | 1,240,736 → 1,240,736 | 651,645 → 651,645 | 589,091 → 589,091 | +0 (+0.00%) | 7.31 / 12.71 m → 7.31 / 12.71 m |
| stress-warren-hallway-inspection | 199×48×240 → 199×48×240 | 2,292,480 → 2,292,480 | 954,575 → 954,575 | 1,337,905 → 1,337,905 | +0 (+0.00%) | 8.63 / 19.09 m → 8.63 / 19.09 m |
| adjacent-game showcase | 242×102×241 → 242×102×241 | 5,948,844 → 5,948,844 | 1,125,089 → 1,125,089 | 4,823,755 → 4,823,755 | +0 (+0.00%) | 19.13 / 35.94 m → 19.13 / 35.94 m |

## Peak working set (cold, MiB)

| map | lightmap stage predicted peak | sampled RSS in Lightmap Bake | sampled RSS in SH Bake | process peak RSS | Lightmap Bake wall (s) |
|---|---|---|---|---|---|
| e24-environment-test | 2,448 → 2,480 | 1,367 → 1,329 | 155 → 109 | 1,397 → 1,377 | 9.43 → 9.62 |
| campaign-test | 2,379 → 2,447 | 1,467 → 1,482 | 508 → 477 | 1,864 → 1,877 | 4.29 → 4.72 |
| stress-street | 7,053 → 7,063 | 1,944 → 1,951 | 676 → 680 | 2,133 → 2,124 | 47.04 → 50.19 |
| stress-warren-crates | 16,384 → 16,384 | 4,848 → 4,824 | 1,938 → 1,908 | 4,850 → 4,824 | 54.89 → 53.39 |
| stress-warren-hallway-inspection | 16,384 → 16,384 | 6,693 → 6,703 | 3,399 → 3,401 | 8,364 → 8,763 | 340.56 → 344.31 |
| adjacent-game showcase | 16,384 → 16,384 | 6,318 → 6,297 | 4,832 → 4,923 | 11,600 → 11,605 | 71.52 → 72.68 |

The predicted peak includes the partition window's share, which fills the budget on large maps (Task 14), so it reads 16,384 MiB there.

## Edits: layers missed and shadowmask re-bakes through shared cut faces (M1 dev)

| map | edit | lightmap layers missed (of) | shadowmask layers missed (of) | re-baked with their cut group (phase 4) | Total (s) |
|---|---|---|---|---|---|
| e24-environment-test | light | 5 (7) → 4 (7) | 5 (7) → 4 (7) | 0 | 5.94 → 5.56 |
| e24-environment-test | brush | 7 (7) → 7 (7) | 7 (7) → 7 (7) | 0 | 11.12 → 8.73 |
| campaign-test | light | 5 (14) → 3 (15) | 5 (14) → 3 (15) | 0 | 24.79 → 25.36 |
| campaign-test | brush | 8 (14) → 9 (17) | 8 (14) → 9 (17) | 0 | 27.11 → 28.12 |
| stress-street | light | 8 (44) → 6 (44) | 8 (44) → 6 (44) | 0 | 27.81 → 26.43 |
| stress-street | brush | 9 (44) → 11 (44) | 9 (44) → 11 (44) | 0 | 31.94 → 31.21 |
| stress-warren-crates | light | 3 (202) → 4 (211) | 3 (202) → 4 (211) | 0 | 28.14 → 28.62 |
| stress-warren-crates | brush | 106 (202) → 133 (214) | 106 (202) → 133 (214) | 0 | 62.45 → 67.53 |
| adjacent-game showcase | light | 4 (11) → 4 (11) | atlas hit → atlas hit | atlas hit | 141.30 → 141.65 |
| adjacent-game showcase | brush | 12 (12) → 11 (11) | 12 (12) → 11 (11) | 0 | 206.40 → 206.15 |

