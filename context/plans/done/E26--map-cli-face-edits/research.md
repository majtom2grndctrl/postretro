# E26--map-cli-face-edits — research

Read at 2aed80523, 2026-12-13; reconciled with `ready/E26--trenchbroom-install/` at b1f76eee7. Findings that inform the brief without deciding it.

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

- `faceattribs.defaults` takes `offset`, `scale` (ignored unless two values), `rotation`, plus surface fields and `materialName`; `BrushBuilder` applies them to new faces. v2026.2 reads config version 9 only; master reads 9 and 10. Pinned against v2026.2 in `done/E26--trenchbroom-install/research.md` (`parseFaceAttribsConfig`, `ParseGameConfig::checkVersion`).
- Valve lock (`ParallelUvCoordSystem::transform`): axes become columns of `worldToTex * inverse(M)`; rotation += `computeRotationAngle`, normalised and corrected to 4 places; offset recomputed so the face centre keeps its UV, wrapped by texture size. Scale never changes. Exact for quarter turns. Mirroring is carried in the axes, not the scale sign.
- Standard lock (`ParaxialUvCoordSystem::transform`): axes fixed per normal; rotation and scale recomputed from projected old axes (U if width ≥ height, else V; sign flip on one plane index); offset through the invariant point. Exact for axis-aligned quarter turns apart from the U/V choice.
- Valve rotation is a stored field; `measureAngle` is a UI helper only.

## Game side, not engine work

- The team's prefab sync compares each face's rotation field raw (tolerance 1e-6). Its generator writes rotation 0 for every face, turned axes included. TrenchBroom's own move rewrites the field (design doc §10), so the sync would flag an editor move too. Fix belongs in the sync: compare projection, not the field.
- Its generator defaults to scale 1 and passes 2 per prefab. Its TrenchBroom setup script writes `faceattribs.defaults.scale = [2, 2]` into a game config it generates in TrenchBroom's per-user games folder from the SDK's, with the value as a constant in the script. So the editor's value already has its source in the game's repo; the per-user config is generated output.
- Engine dev maps: 125,679 face lines at `1 1`, a handful at other scales. The default is a project value, not an engine constant.

## Face defaults source

- Reading TrenchBroom's per-user games folder makes output differ per machine: an agent in CI or a cloud sandbox has no TrenchBroom, so it would write `1 1` where the author's machine writes `2 2`. Rejected for that reason.
- Rejected rival: a game config file kept in the project and linked into TrenchBroom. It is TrenchBroom's native file, but the project's copy drifts from SDK updates to tags and excludes; generating TrenchBroom's config from `postretro.toml` picks those up.
- No SDK command installs TrenchBroom's game files today. `docs/level_design.md` has authors copy or link `sdk/TrenchBroom/` by hand and edit `searchpath` in the copy; projects with their own config copy the `tags` block by hand.
- Texture names: TrenchBroom matches them without regard to case, and the compiler lowercases them (`build_pipeline.md` §Texture name resolution). A case variant is the same texture to every reader, so `rename-texture` matches the same way.

## Manifest reads (owner, 2026-12-13)

Every `postretro map` edit verb reads `postretro.toml` before planning; a manifest the shared reader refuses exits 1, refused, as `trenchbroom install`, `run` and `refs` exit on it as built: one reader, one exit status in every command (owner, 2026-12-13, revising the same day's exit 2).

## Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| RT-1 | `rename-texture` over three maps; the second is read-only, or changed on disk after the plan | every file's read-only and unchanged-on-disk test runs before the first write | nothing written anywhere; exit 1; the refusal names the second map |
| RT-2 | `rename-texture` given two paths that reach one map (a file and its folder, or a symlink) | paths deduplicate by canonical path before planning | the map is planned and written once and reported once; exit 0 |
| LK-1 | a relative `face set` selects the same face in two instances of one link | the first selected instance in file order is the source; later selections of that face are copies | the op applies once; every instance ends with the source's result carried by its motion |
| LK-2 | `face set scale=2,2` in one instance; a copy drew its texture differently (restated by the owner, 2026-12-21) from the source's carried face before the edit | the whole source face is carried, not the one field | the copy's face line equals the carried source face; the report flags that copy |
| LK-3 | the same swap by `retexture` in one turned instance, and by `rename-texture` | `retexture` carries the edited face; `rename-texture` renames each face in place | `rename-texture` leaves every alignment field byte-identical in every instance |
| DA-1 | one run creates several faces of one texture, or resets every face of it | the tally counts the map as read, never faces the run writes | every new or reset face in the run takes one scale, whatever the operation order |
| RT-3 | `rename-texture stone/a stone/b` over a map holding `STONE/A` and `stone/a` | match without regard to case, as readers do | both renamed to `stone/b` as typed |
| FT-1 | `face align fit` on a texture whose PNG is found but whose size cannot be read | `fit` treats it as not found | refuses and names the file |
| SL-1 | a selection holds a container and its member (a brush entity and its brushes, a group and a brush in it) and a relative op runs | faces deduplicate after expansion, before any op, as `move`'s `once_each` does | each face takes the op once; the report counts it once |
| LK-4 | a face edit in an unlocked instance whose linked copy lies in a locked region | each carried copy runs the lock test before anything is written | refuses, exit 1, naming the copy and the region; with `--force-lock` it lands and flags the copy |
| LK-5 | `retexture` of one face in one instance of a three-instance link, under `--dry-run` | the count is taken over every face the run changes, carried copies included | the report counts three faces under the old name |
| LK-6 | `retexture` in one instance of a link whose quarter-turned copy TrenchBroom saved | the carried face is compared with the copy's face by value before it is written | a copy whose alignment equals the carried face within the precision the face line is written at keeps its alignment text; its line changes only in the texture name |
| FT-2 | `show`, and a linked carry, on a face whose PNG is found but whose size cannot be read | treated as not found, as `fit` treats it (FT-1) | `show` says the size cannot be read and prints no texel numbers; the carry warns naming the file and wraps by 1 |
| RT-4 | `rename-texture` over three maps; the third is read-only and holds no match | only maps the run changes take the read-only and changed-on-disk tests and are written | the first two are renamed; the third is read, not written, and reported unchanged; exit 0 |
| RT-5 | `rename-texture` over three maps; the second holds a lost earlier write; the I/O fails on the third | each file's loss is read before any write; a record is stored for each file written, and only those | warns naming the second map; records the first two; the third keeps its earlier record |
| RT-6 | `rename-texture` over three maps; the second's folder refuses a new file | the pre-check runs `save`'s own tests (file read-only, changed on disk); a folder refusing the temporary file fails at save | the first map is written; the run reports the maps written and exits 1 |
| DA-3 | the map holds `stone/a` at `2 2`; the project sets offset `16,0` and no rotation | each field resolves on its own | the new face takes scale `2 2` (map), offset `16 0` (project), rotation 0 (built-in); text and `--json` name each field's source |
| FS-2 | `face set rotation=R` on a Valve face whose stored field is S | the axes turn by R − S about the normal, then the field is written; pin against v2026.2 `ParallelUvCoordSystem::setRotation` | `rotation=S` leaves the face line unchanged; `rotation=S+90` equals `rotation+=90` |
| DA-2 | the map holds `STONE/A` at `2 2` and `stone/a` at `2.0 2.0`; a new face takes `stone/a` | the tally groups names without regard to case and scales by value | the new face takes `2 2` and the report counts both |
| FS-1 | `face set scale=0,2` or `scale*=0`; `face align fit 0,1`; `show` or a carry on a face the map holds at scale 0 | a typed zero is checked before planning; a held zero is read as TrenchBroom draws it (pin `safeScale` in v2026.2's UV coordinate systems) | the typed forms are bad arguments, exit 2; `show` and carries read a held 0 as 1 |
| LK-7 | `rename-texture` where `<old>` sits in a link whose instances are not proved copies | no proof runs; each instance's faces rename in place | every instance renamed; no refusal; alignment fields byte-identical |
| VX-1 | a Valve face edit carried into an instance turned 30° | the carry is checked against TrenchBroom v2026.2's output for the same carry | the projection invariant holds within the precision the face line is written at, and the fields equal TrenchBroom's |
