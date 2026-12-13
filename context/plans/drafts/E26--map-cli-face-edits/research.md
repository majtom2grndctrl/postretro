# E26--map-cli-face-edits — research

Read at 2aed80523, 2026-12-13. Findings that inform the brief without deciding it.

## Trial report (game team, 0.3.0)

Works: light and entity retunes (21 lights in one run, 32 linked sconces in one edit, diffs show only changed lines); simple rooms, doorways and stairs on small maps, still compiling; `leaks` in about 2 s on a large kit map; groups and linked groups survive.

Asked of the next release: face retexture and alignment, a default face scale, rotate and duplicate, wildcards in `label:` lookups, geometry edits across turned prefab copies.

Blocks the large maps: no retexture or alignment; new faces at scale 1; geometry edits refused in turned prefab copies; no rotate, copy or prefab placement (a row of 8 lights took 8 runs); a move rewrites Valve rotation fields and the team's prefab sync flags the instance as hand-edited.

## Tool today

| Fact | Symbol |
|---|---|
| `set` refuses non-entities: "is not an entity; keys belong to entities" | `verbs::edit::set::edit_entities` |
| Only `push` edits a face selection | `verbs/edit/reshape/push.rs` `plan` |
| Faces select by face descriptor or `kind:face`; `texture:` matches faces | `select::Matcher::Texture { faces }` |
| Face writer prints surface fields verbatim; no alignment logic | `style::face_line` |
| New faces: offset 0, rotation 0, scale `1 1` literals; Valve axes from TrenchBroom's initial-axes rule | `exact::write::new_surface`, `initial_axes` |
| Cut verbs' exposed faces inherit the texture name only | `verbs/edit/reshape/exposed.rs` `Exposed::surface` |
| Translation lock: Valve shifts offsets and rewrites rotation via `measure_angle`; Standard shifts offsets via paraxial axes | `edit::translate::{translate_face, lock_rotation}`, `query::diff::lock::paraxial_axes` |
| No face transform under rotation exists | — |
| Geometry verbs refuse turned or mirrored instances | `verbs::edit::linked_exact::Links::exact_counterparts` |
| Instance motion is any rigid rotation or mirror plus translation | `merge::linked::Motion`, `Motion::rigid` |
| Embedded SDK game config read for `tags` and material excludes only | `game_config::GameConfig` |
| SDK game config sets no `faceattribs.defaults` | `sdk/TrenchBroom/GameConfig.cfg` |

## TrenchBroom (current master, read 2026-12-13; re-pin against v2026.2)

- `faceattribs.defaults` takes `offset`, `scale`, `rotation` (plus surface fields): `parseFaceAttribsDefaults` in `ParseGameConfig.cpp`; `BrushBuilder` applies them to new faces. Config versions 9 and 10 parse.
- Valve lock (`ParallelUvCoordSystem::transform`): axes become columns of `worldToTex * inverse(M)`; rotation += `computeRotationAngle`, normalised and corrected to 4 places; offset recomputed so the face centre keeps its UV, wrapped by texture size. Scale never changes. Exact for quarter turns. Mirroring is carried in the axes, not the scale sign.
- Standard lock (`ParaxialUvCoordSystem::transform`): axes fixed per normal; rotation and scale recomputed from projected old axes (U if width ≥ height, else V; sign flip on one plane index); offset through the invariant point. Exact for axis-aligned quarter turns apart from the U/V choice.
- Valve rotation is a stored field; `measureAngle` is a UI helper only.

## Game side, not engine work

- The team's prefab sync compares each face's rotation field raw (tolerance 1e-6). Its generator writes rotation 0 for every face, turned axes included. TrenchBroom's own move rewrites the field (design doc §10), so the sync would flag an editor move too. Fix belongs in the sync: compare projection, not the field.
- Its generator defaults to scale 1 and passes 2 per prefab; its TrenchBroom setup writes `faceattribs.defaults.scale = [2, 2]` into a game config generated from the SDK's. That generated config is what this brief reads.
- Engine dev maps: 125,679 face lines at `1 1`, a handful at other scales. The default is a project value, not an engine constant.

## Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| RT-1 | `rename-texture` over three maps; the second is read-only, or changed on disk after the plan | every file's read-only and unchanged-on-disk test runs before the first write | nothing written anywhere; exit 1; the refusal names the second map |
| RT-2 | `rename-texture` given two paths that reach one map (a file and its folder, or a symlink) | paths deduplicate by canonical path before planning | the map is planned and written once and reported once; exit 0 |
| LK-1 | a relative `face set` selects the same face in two instances of one link | the first selected instance in file order is the source; later selections of that face are copies | the op applies once; every instance ends with the source's result carried by its motion |
| LK-2 | `face set scale=2,2` in one instance; a copy's offset or rotation differed from the source's carried face before the edit | the whole source face is carried, not the one field | the copy's face line equals the carried source face; the report flags that copy |
| LK-3 | the same swap by `retexture` in one turned instance, and by `rename-texture` | `retexture` carries the edited face; `rename-texture` renames each face in place | `rename-texture` leaves every alignment field byte-identical in every instance |
| DA-1 | one run creates several faces of one texture, or resets every face of it | the tally counts the map as read, never faces the run writes | every new or reset face in the run takes one scale, whatever the operation order |
| FT-1 | `face align fit` on a texture whose PNG is found but whose size cannot be read | `fit` treats it as not found | refuses and names the file |
