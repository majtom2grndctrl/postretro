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
| RG-8 | `clone` of a group holding a `map_region` with `locked` 1 and a `map_note` | region copied first, then the lock test on copied members against the copied region | refuses without `--force-lock`; duplicated region `name` warns; note copies verbatim |
