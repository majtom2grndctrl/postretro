# E26--map-cli-rigid-transforms — research

Read at 2aed80523, 2026-12-13; reconciled with promoted `ready/E26--map-cli-face-edits/` at d2daca1ee. Trial report and TrenchBroom findings: `../../ready/E26--map-cli-face-edits/research.md`.

## Tool today

| Fact | Symbol |
|---|---|
| Geometry verbs refuse a link instance whose linear part is not identity | `verbs::edit::linked_exact::Links::exact_counterparts` |
| Instance motions: any rigid rotation or mirror plus translation; linear part snapped to integers | `merge::linked::Motion`, `verbs::edit::linked::Rigid::tidy` |
| Facing keys turn and mirror; unknown class or `.mdl` model refuses | `edit::facing::turned` |
| `_tb_transformation` read as a hint; written by group translation only, nested groups composed | `edit::ops::translate_group`, `verbs::edit::moves` |
| A whole instance moves alone; a member selected with its counterpart moves once | `verbs::edit::moves`, `verbs::edit::remove::outermost` |
| `--grid` only on `brush`, `push`, `clip`, `carve`, `intersect`; reshape tests only vertices the source did not hold | `verbs::edit::mod`, `reshape::made_off_grid` |
| Nothing writes `_tb_id` or mints a link id today | — |
| Descriptors match before the grammar; `key:label=<glob>` matches labels | `select::mod` |

## Trial maps

82 maps, 5,624 linked instances, no nested group, linked or plain (counted 2026-12-13). Nested links do not limit the consumer.

## Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| RG-1 | `clone --count 0`, `-1`, `2.5` | arguments parse before the map is read | bad arguments, exit 2; `--count 1` is the default |
| RG-2 | `clone --by 0,0,0` | each copy compared with the source before writing | a copy coinciding with its source refuses and names it |
| RG-3 | `clone` of a member inside a linked instance, other instances turned and mirrored | copy made in the selected instance, then carried into every other by that instance's motion, step turned into its frame (as `add` mirrors) | copy joins the member's group in every instance; the link proves after |
| RG-4 | `rotate 90` of a selection holding member M in instance A and M's counterpart in mirrored instance B | `move`'s dedup: first in file order leads; the counterpart takes the carried turn about the carried pivot | each copy turns once; reported once; link proves |
| RG-5 | `clone` of a fixture inside a locked region with copies outside; `rotate` carrying an object into a locked region | lock test at each copy's place; the source place only when the source changes | clone-out writes unflagged; rotate-in and clone-in refuse unless `--force-lock` |
| RG-6 | `clone` of a linked instance holding a nested unlinked group | fresh `_tb_id` for every copied group, then each member's `_tb_group` re-pointed, then link ids per TrenchBroom's Duplicate; ids derive from the map | no id held twice; no copy names a source group; link ids as TrenchBroom 2026.2's Duplicate writes them (record which); `--dry-run` reports the same ids the run writes |
| RG-7 | `mirror z` of a light with `mangle 0 -45 0`; `mirror x` of a spawn with `angle 30` | `facing::turned` with the mirror's linear part | the values TrenchBroom 2026.2 writes; by hand from the ported rule, `0 45 180` and `150`, to confirm |
| RG-8 | `clone` of a group holding a `map_region` with `locked` 1 and a `map_note` | the locked-region test runs on the copies before anything is written | refuses whatever the flags, `--force-lock` included, naming the region (owner, lock means lock, 2026-12-13); note copies verbatim |
| RG-9 | `rotate 90` and `mirror x` of a selection holding whole instance J and member M of another instance of the same link, once with J first in the file and once with M first | carried motions solved from the instances as read; in J, M's carried motion applies in J's frame as read, then J's own motion carries the whole instance | M turns or mirrors once in every instance's frame, J once as a whole; the link proves copies in both file orders |
| RG-10 | `clone --by 0,512,0` of whole instance J and member M of another instance of the same link | M's copy made and carried into every instance, then J copied with M's copy in it | when the recorded Duplicate rule keeps J's link id, every instance, J's copy among them, holds M's copy; the link proves copies in either file order |
| RG-11 | `rotate 90` and `mirror x` with no `--about` of a 16-aligned group whose bounds centre is off the 16 grid, at `--grid 16` and at `--grid none` | `--grid` read before the default pivot; the pivot computed as TrenchBroom 2026.2 computes it at that grid size, snapping off for `none`; the grid test then runs on it | the pivot TrenchBroom 2026.2 uses at grid 16 and with snapping off (record both) |
| RG-12 | `clone` of a group holding an unlocked `map_region` named `hall` | region copied verbatim; regions re-formed by name after the edit (`map_region`s sharing a name are one region) | the copy joins region `hall`; the report warns the name is shared; `in:hall` selects the members at both places |
| RG-13 | `mirror x` of a light and a brush inside instance A of a link whose instance B is a quarter turn and C mirrored in x | the mirror carried into each frame: plane and linear part conjugated by that instance's motion (x becomes y in B), pivot carried | each copy mirrors across its own carried plane; facing by `facing::turned` with the carried linear part; the link proves copies |
| RG-14 | `rotate 90`, `mirror x` and `clone` of a brush inside a link with an instance turned 30° about the vertical | carried by the instance's motion as `move` carries, points written as TrenchBroom snaps them, faces through the texture-lock transform | lands in the turned instance; the link proves copies; Valve faces keep their projection within the precision the face line is written at |
| RG-15 | a `clone` that would nest a link (a plain group nested inside one instance) | the nesting test runs before any copy is planned, after the selection is reduced to its outermost objects | refuses and names the link; nothing written |
| RG-16 | `clone` of a locked `map_region` alone; of a group whose locked region's brushes hold none of its members; of a group holding an unnamed locked region | the locked-region test runs on each copy itself, apart from membership | each refuses whatever the flags, naming the region; nothing written, `--dry-run` alike |
| RG-18 | `clone` of whole instance J and plain group G nested in J | the selection reduced to its outermost objects first, then the nesting test on what remains | one copy of J holding G's copy, no refusal; the link proves copies |
| RG-19 | `rotate 90` and `mirror x` of an on-grid brush in instance A of a link whose instance B is turned 30° about a grid point that a vertex of B's copy holds | grid test on the selected instance's result first; then carried into each instance, points snapped as TrenchBroom snaps them, with no grid test on carried copies | lands in both; the link proves copies; no grid refusal |
| RG-20 | `rotate 90` with no `--about` of a group spanning `0..48` by `0..32` at `--grid 16` and at `--grid none` | `--grid` read, pivot computed as RG-11 records, then the default-pivot test, then the vertex test | at `--grid 16`, turns when the recorded pivot keeps the 16 grid, else refuses naming the pivot and an `--about` that keeps it; at `--grid none`, turns |
| RG-21 | `rotate 90`, no `--about`, of member M in instance A and its counterpart M′ in quarter-turned instance B | pivot from the bounds of the selection as read, before any reduction; then RG-4's dedup | M turns about that pivot; M′ takes the carried turn about the carried pivot; reported once; the link proves copies |
| RG-22 | a rerun of `clone --by 128,0,0 --count 7`; copies of one run landing on each other | each copy compared with every object as read and every other copy of the run before anything is written | a copy equal in class, keys and place to another object refuses naming it; one at the origin of a different object writes and that object is readdressed |
