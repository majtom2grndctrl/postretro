# E26--map-cli-brush-geometry — plan of record

mode: resumable
status: approved
read at: 5fa1f39c

Source checked against the brief's `read at` 1f9cf67f0: every symbol the Decisions and Path cite exists as described. Since then only `verbs/edit/mod.rs` changed under `crates/tool/src/map/`, for `leaks`, and none of the cited seams moved.

## Corrections
- **`push --by` on an axial face.** The brief says "a pushed face's points move by exactly the push", and that `push --by 5,0,32` on a floor's top face writes the same line as `push 32`. Both cannot hold if the points move by the typed vector (5,0,32). Two pushes that leave a ramp on the same plane must also write the same face. Fix: a pushed face's three points move along one axis only. The axis is the largest component of the face's normal, ties going x, then y, then z. The distance is the exact change of the plane measured along that axis. On an axial face this is the push itself. On the agent-surface ramp, `--by 0,0,6` and `--by -16,0,0` both move the points by (0,0,6). The points stay exact and unsnapped, and a point the printed number cannot state refuses and names the face. Owner approved this reading (2026-12-12): "the push" is the plane's move, not the typed vector.
- **Compiler parse.** The AC row says "The compiler's own map parse reads each plane within one `f32` step." The compiler's map parse lives in the `prl-build` binary target (`parse/map_source.rs` `parse_complete_map`). The library the tool links does not expose it. The tool test will call the parser the compiler calls, `shambler::shalrath::parser::repr::parse_map`, as a dev-dependency (`shambler` is already a workspace dependency). It reads the text the way the compiler's normalization leaves it, and checks that each face point read as `f32` lies within one `f32` step of the tool's exact value.
- **Split report.** `edit/report.rs` pairs objects by node id. A brush that keeps its id therefore reports as changed (`Reshaped`) with no new code, and pieces with fresh ids report as added. Nothing in the entry shape says which source a piece came from. The text report and the `--json` report each gain a `source` on an added piece: the source brush's descriptor as read.
- **`--into`.** `verbs/edit/add.rs` `into` takes groups and layers only. Create verbs add brush entities. `add` keeps its own rule.

## Delegated answers
- **TrenchBroom 2026.2's default alignment for a new face.** Offsets 0, rotation 0, scales 1. The project's `sdk/TrenchBroom/GameConfig.cfg` sets no `faceattribs.defaults`, so TrenchBroom's `BrushFaceAttributes` defaults hold. A Standard face is written `<name> 0 0 0 1 1`. A Valve 220 face is written `<name> [ ux uy uz 0 ] [ vx vy vz 0 ] 0 1 1`. Here `n = normalize(cross(p2 − p0, p1 − p0))` over the face's three written points. When z is `n`'s largest absolute component, `u = normalize(cross((0,1,0), n))`; otherwise `u = normalize(cross((0,0,1), n))`. Then `v = normalize(cross(u, n))`, in `f64` (v2026.2 `lib/TbMdlLib/src/BrushFace.cpp` `BrushFace::create`; `ParallelUVCoordSystem.cpp` `computeInitialAxes`; `include/mdl/BrushFaceAttributes.h`). When two components tie for largest, the build reads `vm::detail::sort_vector` to see which one TrenchBroom picks. The manual alignment row confirms the result in the editor.
- **The exact kernel's number type.** `num-bigint` `BigInt` for plane coefficients, each plane scaled to primitive integers so two planes compare by value; `num-rational` `BigRational` for vertices and volumes. Coordinates reach about 2^19 and the determinants pass 2^120 (`research.md`), so fixed-width integers overflow. These are new direct dependencies of `postretro-cli`, declared in the workspace with a rationale. Both are already in `Cargo.lock`, so nothing new downloads. `num-rational` is already built for the tool through `nalgebra`, but without its `num-bigint` feature, so `num-bigint` is new compile work for the tool.
- **Cylinder rim (Path detail).** The rim follows TrenchBroom's vertex-aligned circle: vertex `i` sits at angle `i·2π/n − π/2` on the ellipse inscribed in the box's cross-section. The cross-section axes are the two axes other than `--axis`, in x, y, z order. Each vertex then snaps to the grid. The angle is computed through `libm`, so a written map is byte-identical on every OS.

## AC-to-proof

Test homes are named in the Tasks table. A cell that says "test" is a `#[test]` in the tool crate.

| # | AC | Proof | Status |
|---|---|---|---|
| 1 | Create verbs read back exactly as the named solid; other bytes unchanged | test per create verb: re-parse, exact compare, byte diff outside the new brushes | achievable as stated |
| 2 | Flat box refuses; one-step box written; corner order irrelevant | test | achievable as stated |
| 3 | `brush convex`: coplanar refuses, fifth point passes, interior point dropped and noted | test | achievable as stated |
| 4 | Stairs off grid refuse; `--steps 1` one box; cylinder losing a side refuses; `--grid none` stairs 64/3 and 8-sided cylinder refuse naming a vertex | test | achievable as stated |
| 5 | `brush room` slabs: inner faces on the box, floor and ceiling span the outer extent, slabs tile the shell exactly with no overlap | test: exact pairwise overlap volume 0, union volume = outer − inner | achievable as stated |
| 6 | `--texture` required; `+z=` per normal; dialect majority, Standard on empty map or tie; quote refuses, exit 1 | test | achievable as stated |
| 7 | Agent-surface block runs in the guide test, each command exit 0; `--into group#212` lands in both booths | `guide_tests.rs` | achievable as stated |
| 8 | Placement: after worldspawn's last brush, or after the `--into` container's last brush; brush entity keys unchanged | test | achievable as stated |
| 9 | `carve`/`intersect` help and the guide state the TrenchBroom differences; the guide states the oblique `--by` rule | `guide_tests.rs`, help test | achievable as stated |
| 10 | `push`: one step passes; to and past the opposite side refuse; oblique without `--by` refuses; an erased neighbour face is dropped and noted | test | achievable as stated |
| 11 | `clip`: a miss and an on-face plane exit 0 unchanged; `--keep both` volumes sum exactly; an empty side refuses | test | achievable as stated |
| 12 | `clip --keep both` then `merge-brushes` gives one brush with the source's planes and surfaces | test running both verbs | achievable as stated |
| 13 | `carve`: face touch changes nothing; pieces plus overlap tile the source; inside refuses; box doorway leaves 2 jambs and a lintel; wedge cutter leaves a sloped side and is removed; one piece reports changed, several report removed + added | test | achievable as stated |
| 14 | `intersect`: inside unchanged; crossed becomes exactly the overlap; a miss or face touch refuses naming `remove`; cutter gone | test | achievable as stated |
| 15 | `--cutter` refusals (also selected, not exactly one brush, not a closed solid); box with `--cutter` is a bad argument; exposed face takes the cutter face's texture; `--texture` overrides | test | achievable as stated |
| 16 | Box carve: exposed face takes the most-area texture, spelled as the brush spells it; ties to first in byte order | test | achievable as stated |
| 17 | `carve` on a group or brush entity cuts each brush it crosses and notes the rest | test | achievable as stated |
| 18 | Unmoved-plane faces keep their lines; reshaped faces in TrenchBroom's order | test | achievable as stated |
| 19 | A brush that is not a closed solid refuses under every reshape verb, named | test | achievable as stated |
| 20 | `clip x=256 --keep front/back`; three clockwise points seen from +x match `x=256` | test | achievable as stated |
| 21 | A brush the plane or cutter crosses but the selection omits keeps its bytes | test | achievable as stated |
| 22 | Pushed texture fields equal `move`'s for the normal component, Standard and Valve; `--by 5,0,32` = `push 32` line; ramp `--by 0,0,6` = `--by -16,0,0`; `--grid none` 37.9995 → 53.9995 unsnapped | test (relies on Correction 1) | achievable as stated |
| 23 | Two faces of one brush pushed together both land, changed once; the first erasing the second refuses, naming it (R7) | test | achievable as stated |
| 24 | `--cutter` that is a brush entity's last brush refuses, writes nothing (R2) | test | achievable as stated |
| 25 | `--cutter` that is a selected brush's linked copy refuses as also selected, naming the link (R4) | test | achievable as stated |
| 26 | Brush cutter inside a linked instance, cutting outside: removed from every instance, each reported, link still proves (R3) | test | achievable as stated |
| 27 | Pieces in split order where the source stood; 0..n comments renumber, others stay (R5) | test | achievable as stated |
| 28 | One refusing brush writes nothing and is named; a noted brush does not refuse; ambiguity without `--all` lists matches (R6) | test | achievable as stated |
| 29 | Split + cutter removal, file restored → next run warns of the lost write; `--dry-run` leaves the record (R8) | test (lost-write seam) | achievable as stated |
| 30 | Each split piece names its source, `--json` too; the brush cutter is listed removed | test (Correction 3) | achievable as stated |
| 31 | Off-grid created vertex refuses, naming it; passes on a finer `--grid` and on `--grid none`; untouched off-grid vertices do not block | test | achievable as stated |
| 32 | Lock: old, new or cutter solid in a locked region refuses; a face touch passes; `--force-lock` writes and flags | test | achievable as stated |
| 33 | A linked copy in a locked region refuses, naming it; `--force-lock` writes every instance and flags the copy (R1) | test | achievable as stated |
| 34 | Create `--into` a locked `map_region` refuses even with `--force-lock`; a cutter or reshaped brush that is a region's own brush refuses the same way | test | achievable as stated |
| 35 | Translated links: every verb lands exactly in every instance, unmoved faces keep their own lines, link proves; turned or mirrored instance refuses; a copy 0.00005 off refuses; `clip x=400` lands at x=600 | test | achievable as stated |
| 36 | Create `--into` a points-only linked group moves by the exact origin difference (616.1 → 816.3 = 200.2); unequal differences refuse | test | achievable as stated |
| 37 | `carve` selecting two copies of one linked brush refuses, naming the link; `push` of a face and its copy moves each once (R9) | test | achievable as stated |
| 38 | A face line corrupted after planning fails the exact compare as an internal error; a non-conserving cut does too; nothing written | test via `Transaction::corrupt` and a test-only plan hook | achievable as stated |
| 39 | Exponent form or an unstatable typed coordinate is a bad argument, exit 2 | test | achievable as stated |
| 40 | `--grid none` ramp clip at z=33.33… writes both pieces; a 17-digit face pushed by a longer vector refuses, naming the face, with no internal error | test | achievable as stated |
| 41 | Parse/print round trip changes no byte; the compiler's parser reads each plane within one `f32` step | test, `shambler` dev-dependency (Correction 2) | achievable as stated |
| 42 | An unknown texture warns and is written; `--dry-run` writes nothing and prints the same report | test | achievable as stated |
| 43 | Measure: brushes in `content/dev/maps` that the exact reading refuses and the `f64` reading accepts | `#[ignore]` measurement `map::exact::measure`, figure recorded here | measure and report. Measured (dev profile, 2026-12-12): 84 maps, 21,013 brushes; the `f64` reading accepts 21,011 and the exact reading refuses **0** of them; neither accepts the other 2. Exact reading of all 21,013 took 6.0 s, about 0.29 ms a brush; the slowest single brush, 8 faces, took 30 ms (`movement-feel.map`). Caveat: no dev map holds a brush TrenchBroom rotated, so this does not measure the 0.001 snap the brief's Path names |
| 44 | TrenchBroom 2026.2 opens each verb's output; a save with no edit changes nothing | owner, TrenchBroom | manual |
| 45 | New faces show TrenchBroom's own alignment, in Standard and Valve 220 | owner, TrenchBroom | manual |
| 46 | `brush room` + carved doorway + spawn + light: `leaks` reports none; it compiles and runs; the player walks through | owner, in-engine. A doorway needs a sealed space beyond it (a second room sharing the wall, or a sealed hull around both), or `leaks` rightly reports the opening | manual |
| 47 | A fresh agent with only `--help` and `--agent-guide` builds a room, a doorway and stairs; `leaks --from` inside reports none; tool calls and missing commands recorded | owner-run agent trial | manual |

## Tasks

Every task belongs to the integrating executor, and each completed task commits together with its `plan.md` update. Task 1 tests the riskiest premise: that real maps read exactly as sound brushes. If it fails, the owner decides before any verb is built. The new modules are sized for §2.1 of the development guide.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Exact kernel, read side, plus the measurement. New `map/exact/`: face-line decimals parsed as exact rationals from the source text; planes as primitive integer coefficients; `Solid::of_brush` (vertices from triples of planes, face polygons, closed, convex, a face on every plane); exact volume. Workspace deps `num-bigint`, `num-rational`. Then an `#[ignore]` measurement over `content/dev/maps` (exact versus `f64` `Hull` soundness, plus wall time). Row 43's figure goes in this plan. **If the exact reading refuses a meaningful share of brushes the `f64` reading accepts, set `status: blocked` and stop for the owner** (Path, first slice). | integrating executor | — | done: kernel tests (5) pass; measurement refuses 0 of 21,011 (row 43); premise holds, no block |
| 2 | Kernel operations: split by plane, positive-volume overlap, hull of points (dropping interior and in-face points), grid test, exact-print test (`style::number` round trip), solid → face lines (three exact points per face, wound clockwise, kept faces keep their source line, TrenchBroom order via `translate.rs` `face_order`), new-face surfaces per dialect (Delegated answer 1), map dialect majority | integrating executor | 1 | done: `map::exact` tests (11) pass — split conserves volume, overlap needs volume, hull drops inner and in-face points, written box reads back the same solid, an unprintable vertex refuses; Valve axes and the tie rule match TrenchBroom's code |
| 3 | Edit seams: a brush constructor and insert-at-position in `document/mutate.rs`; `Post::Shape` (re-parsed brush equals the planned solid exactly) and volume conservation in `edit/mod.rs`; `Locks::solid` fed from an exact solid; an exact translation per link (solved from one brush's exact vertices, checked on every member brush plane and every written point-entity origin; a turned or mirrored instance refuses); `--into` widened to brush entities for create verbs; split-piece `source` in the report (Correction 3) | integrating executor | 2 | done: `Document::new_brush`, `Entity::splice_brush`, `Brush::set_faces`; `Post::Shape` and `Post::Volume` checked on the re-parse; `Transaction::{add,reshape,split}_brush`; `Links::exact_counterparts` (`verbs/edit/linked_exact.rs`); `Report::Source` on added pieces. Locks reuse `shape_of` on the planned brush. `--into` for brush entities lands with the create verbs (task 4). Existing map suite: 506 pass. Each seam is proved through its verb rows (27, 30, 35, 36, 38) |
| 4 | Create verbs: `brush box`, `convex`, `ramp`, `stairs`, `cylinder`, `room`. Argument parsing (plain decimals, exponent and unstatable refusal, `--texture`, `±axis=`, `--grid`, `--into`), placement, lock, linked carry, texture warning. Rows 1–6, 8, 31, 32 (create), 34 (create), 36, 39, 42 | integrating executor | 3 | |
| 5 | `push`: distance and `--by`, oblique refusal, the move along one axis (Correction 1), texture lock reusing `translate_face`'s rule for the normal component, dropped faces, R7 order, linked dedupe. Rows 10, 18, 22, 23, 37 (push), 40 (push) | integrating executor | 3 | |
| 6 | `clip`, `carve`, `intersect` and the cutter: plane forms and front and back, `--keep`, cutter resolution and removal (R2, R3, R4), the order of cuts, the exposed-face texture rule, entity, group and region expansion, pieces inserted in split order (R5), atomic refusal (R6), lost-write record (R8), split report, linked translation and refusals (R9). Rows 11–17, 19–21, 24–30, 33, 35, 37 (carve), 38, 40 (clip) | integrating executor | 3, 5 for shared reshape plumbing | |
| 7 | Docs and surface: `EDIT_VERBS` and `--help` for every verb; `docs/map-agent-guide.md` verb section, the agent-surface block, and the TrenchBroom-difference and oblique `--by` sentences; guide test runs the block. Rows 7, 9, 41 | integrating executor | 4, 5, 6 | |
| 8 | `/preflight`, then `/review-panel` → `/fix-review-findings` loop; full tool-crate gate | integrating executor | 7 | |
