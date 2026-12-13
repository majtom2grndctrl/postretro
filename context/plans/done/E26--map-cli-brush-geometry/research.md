# E26--map-cli-brush-geometry — research

Read at 1f9cf67f0. Findings that inform the brief's decisions; the brief concludes, this file argues.

## Where the code stands

| Fact | Symbol | Consequence |
|---|---|---|
| No verb makes or reshapes a brush | `verbs/edit/mod.rs` `EDIT_VERBS`; `verbs/edit/add.rs` `run` takes existing brushes through `Transaction::take_brush` | The capability is absent, not partial |
| The tree appends a brush but constructs none | `document/mutate.rs` `Entity::push_brush`; `Document::new_entity` has no brush counterpart | A new brush needs a constructor that prints through the style module |
| Postconditions know keys and presence only | `edit/mod.rs` `Post`, `holds`, `structure_fault` | A shape postcondition is new |
| Geometry is `f64` with fixed tolerances | `geometry.rs` `ON_PLANE_EPSILON`, `Solid::from_planes`, `Hull::of`, `Hull::overlaps` | Nothing exact exists yet |
| Locks test a planned solid | `edit/lock.rs` `Locks::solid`, `shape_of` | A new or reshaped brush is tested before it is written |
| Linked carry is points and vectors | `verbs/edit/linked.rs` `Rigid::point`, `Rigid::vector`, `Links::counterparts`, `Links::parted` | A translated instance needs its translation made exact (next row); a turned one needs a face carried through a rotation |
| The copy proof ignores alignment | `merge/linked.rs` `match_instances_where` and `motion_between` compare planes, within `ON_PLANE_EPSILON`, and texture names; `verbs/edit/linked.rs` `faces_alike` compares only point entities' facing keys | The tool's own proof passes whatever alignment a mirrored face takes, and proves copies only within a tolerance |
| An instance's translation is solved in `f64` | `merge/linked.rs` `motion_between`; `verbs/edit/linked.rs` `Rigid::tidy` snaps the linear part only | A cutter or new brush carried into another instance is not exact until the translation is made exact |
| Face lock under translation exists; under rotation it does not | `edit/translate.rs` `translate_face`, `lock_rotation`, `face_order` | `push` reuses the translation rule's texture lock, for the push's component along the normal, not its snapped points; rotation is `rotate`'s |
| A resized brush is removed plus added to `diff` | `query/diff/report.rs` `Report::Reshaped` (same bounds only) | The edit report pairs by what the run did, not by `diff`'s rule |
| Big-number crates are already built | `Cargo.lock` `num-bigint`, `num-rational` | An exact kernel adds no new download |
| Dev maps are Standard; the parser reads both dialects | `content/dev/maps/campaign-test.map` header; `document.rs` `Surface::states_axes` | Valve 220 fixtures must be made for this brief |

## Why exact, and why only here

A plane through three integer points has an integer normal. A vertex is the meet of three planes, a ratio of determinants. With coordinates up to 2^19 the determinants pass 2^120, so fixed-width integers overflow; the kernel needs big integers or rationals.

The exact kernel answers only what a verb decides: is the result closed and convex, does every plane carry a face, is each new vertex on the grid, does a cutter overlap. The lock test and region membership stay on `Hull` in `f64`: they fail closed already, and one rule serves reads and locks (`build_pipeline.md` §Edit verbs).

Risk: a map TrenchBroom rotated holds face points snapped within 0.001. Read exactly, four such planes need not meet at one vertex; the solid gains sliver faces or a plane loses its face. The brief's first slice measures how often.

## Written planes

TrenchBroom keeps a loaded face line unchanged and only reorders faces (design doc §10, merged-brush row). So any three exact points on a plane, wound clockwise from outside, survive an editor save. The tool does not need to imitate the points TrenchBroom's own brush tools would pick; it needs TrenchBroom's face order and number text, which the style module has.

A push along an oblique normal moves points by an irrational amount. A vector push moves them by typed decimals and stays exact; that is why an oblique face needs `--by`.

## Cutter order

`carve` and `intersect` are `clip` repeated over a cutter's planes. Each plane splits what is left of the brush; a carve keeps the pieces outside the cutter, an intersect the one piece inside. A convex cutter is the intersection of its half-spaces, so an arbitrary convex cutter costs no more kernel than a box.

Splitting by axial planes first, in the order x low, x high, y low, y high, z low, z high, peels full-height pieces first. For a wall along either horizontal axis, a doorway box then leaves two jambs and one lintel. A brush cutter's oblique planes follow, in the order its face lines stand in the file. Any fixed order is correct; this one matches how authors build doorways and keeps piece counts low.

## Ordering pins

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| R1 | A carve inside linked instance A; instance B's copy lies in a locked region | Lock test on each mirrored copy, old and new shape, before anything is written | Refuses, naming B's copy and the region; `--force-lock` writes and flags the copy |
| R2 | `--cutter` names the only brush of a brush entity | Cutter removal checked as `remove` checks it, before the cut is planned | Refuses, as `remove` does: removing every brush of the entity leaves it with none |
| R3 | `--cutter` inside instance A of a link; the selected brush outside every instance | Cut planned against the cutter as read; then the cutter and each copy are removed | The selected brush is cut; the cutter and each copy report as removed; the link still proves copies |
| R4 | Selected brush in instance A; `--cutter` names its copy in instance B | The selection's mirrored copies count as selected before the cutter check | Refuses as a cutter that is also selected, naming the link |
| R5 | Entity holds [A, cutter, B]; carve A and B, each into three pieces, in a map numbered 0..n | Pieces planned from the brushes as read; inserted where each source stood; cutter removed; comments renumbered last | File order is A's pieces, then B's; `// brush N` runs 0..n again; a map whose comments were not 0..n keeps them as written |
| R6 | `carve --all` over three brushes, one wholly inside the cutter, one the cutter misses | Every brush's precondition runs before anything is written | Refuses, writes nothing, names the brush inside the cutter and names `remove`; the missed brush is noted, not refused |
| R7 | Push two faces of one brush; the first push erases the second face | Operations in selection order; each reads the state the last left | Refuses, naming the second face as erased by the first push; writes nothing |
| R8 | `carve` with a brush cutter; the file is then restored to its bytes before the run | Verify, write, then record; the next run reads the record before its own write | The next run warns of a lost write naming the source brush, the pieces and the cutter |
| R9 | `carve --all` over two linked instances, selecting a brush and its copy, with a box cutter in world coordinates | Copies found before any cut is planned; carrying A's cut into B and cutting B where typed would disagree | Refuses and names the link; a `push` of a face and its copy dedupes, as `move` does, since a vector carries the same in every instance |

## Not verified

- TrenchBroom 2026.2's default alignment for a new face in each dialect. Delegated; the owner's manual row confirms.
- TrenchBroom's texture-lock rule for a face under rotation or reflection (`ParaxialUVCoordSystem::transform` and its Valve sibling). Needed only to mirror into turned instances.
- Whether TrenchBroom compares alignment when it decides linked instances are still copies.
- Design doc §4.3's "face within a few degrees of an axis, a known compiler hazard". A search of `crates/level-compiler/src` found no check or diagnostic for it. The brief carries no such refusal.
- The seven-second edit on a large map (roadmap, Entity edits) was not re-measured; these verbs add one solid's work to it.

## Commitments this brief inherits

| Commitment | Source |
|---|---|
| Geometry verbs are in scope | design doc §9, owner decision 1 (2026-11-27) |
| Exact geometry ships with this step | design doc §7, order as built (owner, 2026-12-02); `plans/done/E26--map-cli-entity-edits` Non-goals |
| One transaction, lock test, report, lost-write record, editor warning | `build_pipeline.md` §Edit verbs |
| Linked edits mirror like TrenchBroom or refuse | design doc §6.5; `plans/done/E26--map-cli-entity-edits` Decisions |
| Off-grid check defaults to grid 1 | `drafts/map-cli--prefab-map` Checks |
| No verb sets a brush's occluder role | design doc §4.3 |
| Game-neutral: no game name in code, defaults or docs | design doc §3 |
