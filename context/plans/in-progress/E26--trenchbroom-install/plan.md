# E26--trenchbroom-install — plan of record

mode: compact
status: active
read at: 68b5c007

## Corrections
- Source unchanged under `crates/`, `sdk/` and `docs/` between the brief's `2aed80523` and `68b5c007`; the Decision reads stand.
- TrenchBroom's bundled games live under `app/TrenchBroom/resources/games/` at v2026.2, not `app/resources/games/`. No Decision depends on the path.
- `Generic`'s shipped `GameConfig.cfg` uses bare keys (`version: 9`, `name: "Generic"`), so a user folder's config is not always JSON. The same-`name` scan reads a strict JSON config and falls back to the first top-level `name` key; a config that yields no name declares none.

## Delegated answers
- Shipped games at v2026.2, name (folder): `D-Day Normandy` (`DDayNormandy`), `Daikatana`, `Digital Paint: Paintball 2` (`DigitalPaintball2`), `Generic`, `Half-Life` (`Halflife`), `Heretic 2` (`Heretic2`), `Hexen 2` (`Hexen2`), `Kingpin`, `Neverball`, `Quake`, `Quake 2` (`Quake2`), `Quake 3` (`Quake3`), `Quetoo`, `SoF`, `Wrath`. Read from each `GameConfig.cfg`'s `name` at tag v2026.2; fixed in `trenchbroom::shipped`.
- `@include` in an FGD resolves against the including file's folder and refuses an absolute path or one leaving the base folder by `..`, judged lexically; the file opens through the OS, so a symlinked include target is followed (`FgdParser::handleInclude`). The generated `postretro.fgd` includes sibling names only.
- `Games/<game>/Path`: the key joins with `/` on every platform (`pathAsGenericQString`); the value is the native path string, `\` on Windows (`pathAsQString` uses `wstring()`). The install writes the key with `/` and the value with the host's separator.
- TrenchBroom locks `Preferences.json` with a `Preferences.json.lck` `QLockFile` while it reads or writes. The install does not take that lock; it warns while TrenchBroom runs, as the brief decides.
- `edit` verbs (`map::verbs::edit::refs::guard`) keep skipping mod scripts when the manifest does not read: the brief moves map edits onto the manifest in `E26--map-cli-face-edits`, and only `refs` refuses here.
- Whether TrenchBroom follows a symlinked FGD, `assets/` and a Windows junction, and reads the generated config: not runnable here (no TrenchBroom, no macOS or Windows host). Owner manual rows 1–2 carry it; source reading says POSIX links resolve (`Disk::openFile`, the research's `Disk::find`).

## AC-to-proof

Tests live in `crates/tool/src/trenchbroom/` unit suites unless named otherwise; every install test runs against a temporary `--trenchbroom-dir`.

| AC | Proof | Status |
|---|---|---|
| A1 every key → config, generated FGD, links, marker | `install_with_every_key_writes_config_fgd_links_and_marker` | achievable as stated |
| A2 no `definitions` → FGD links SDK, no `postretro-sdk.fgd` | `install_without_definitions_links_the_sdk_fgd` | achievable as stated |
| A3 no table → `Postretro`, no defaults | `install_without_a_table_installs_postretro` | achievable as stated |
| A4 folder sanitising, empty refuses, shipped refuses under `--force` | `game_folder_*`, `shipped_game_refuses_even_under_force` | achievable as stated |
| A5 `Preferences.json` keep/create/unparseable | `preferences_*` | achievable as stated |
| A6 second run writes nothing; face change rewrites only config | `second_run_writes_nothing_*` | achievable as stated |
| A7 `--dry-run` lists every write, folder byte-identical | `dry_run_lists_every_write_and_writes_nothing` | achievable as stated |
| A8 foreign marker / same `name` elsewhere | `foreign_marker_*`, `another_folder_declaring_the_name_*` | achievable as stated |
| A9 moved-project marker adopted; `--manifest other.toml` marker refuses | `marker_of_a_moved_project_*`, `marker_of_another_manifest_*` | achievable as stated |
| A10 A→B→A with profiles refuses, `--force` keeps profiles | `renamed_back_*` | achievable as stated |
| A11 manual install refuses, `--force` keeps profiles | `manual_install_*` | achievable as stated |
| A12 linked game folder refuses; `--force` real folder + profile copies | `linked_game_folder_*` | achievable as stated (POSIX symlink in test) |
| A13 P1 linked config and FGD into SDK | `linked_entries_into_the_sdk_*` | achievable as stated |
| A14 rename A→B | `rename_moves_the_install_*` | achievable as stated |
| A15 P9 rename into a refusing B | `rename_into_a_refusing_folder_*` | achievable as stated |
| A16 P10 `My Game` → `MyGame` | `rename_within_one_folder_*` | achievable as stated |
| A17 P11 rename leaves link targets | `rename_removes_links_as_links` | achievable as stated |
| A18 P12 `Half-Life`, `Half Life` | `shipped_game_*` | achievable as stated |
| A19 P8 `refs` with no manifest | `crates/tool/tests/trenchbroom_manifest.rs` | achievable as stated |
| A20 P2 walk, `..`, linked path | `one_project_by_three_paths_*` | achievable as stated |
| A21 P3 stop after first write; stop before prefs | `stopped_run_*` (fault seam) | achievable as stated |
| A22 P4 dry-run refuses alike | `dry_run_refuses_as_the_run_would` | achievable as stated |
| A23 P5 relative `--trenchbroom-dir` | `relative_trenchbroom_dir_*` (binary test) | achievable as stated |
| A24 P6 `definitions` path rule; link out of project installs | manifest unit + `definition_linking_outside_*` | achievable as stated |
| A25 reserved / duplicate / missing FGD names | `definition_*_refuses` | achievable as stated |
| A26 install root without the SDK config | `install_root_without_the_sdk_config_refuses` | achievable as stated |
| A27 linking fails → copies listed | `failed_links_copy_and_report` (linker seam) | achievable as stated |
| A28 strict manifest in install, `run`, `refs`; shape refusals | manifest units + `crates/tool/tests/trenchbroom_manifest.rs` | achievable as stated |
| A29 P7 `mod_root`, `mod_roo` | manifest units | achievable as stated |
| A30 detection warns / unavailable note | `install_notice_*` (detector seam) | achievable as stated |
| A31 help and exit statuses | `crates/tool/tests/trenchbroom_manifest.rs` | achievable as stated |
| A32 per-platform user folder | `user_folder_resolves_per_platform` (Linux here) | achievable as stated; macOS and Windows arms run only on those hosts |
| A33 engine and `prl-build` read no `[trenchbroom]` (grep gate) | `engine_and_compiler_read_no_trenchbroom_table` | achievable as stated |
| A34 docs commands and grep gates | `docs_*` gates | achievable as stated |
| M1 owner, macOS TrenchBroom 2026.2 | owner, in-editor | manual |
| M2 owner, Windows without symlink rights | owner, in-editor | manual |
| M3 two projects on one machine | owner, in-editor | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Strict manifest reader with close matches, `[trenchbroom]` table and shape refusals; `refs` refuses a found manifest that does not read | integrating executor | — | done: `manifest::{strict,trenchbroom}` units, `tests/trenchbroom_cli.rs` |
| 2 | Lift TrenchBroom detection out of `map::editor` | integrating executor | — | done: `editor_process.rs`; `map::editor` keeps the map write notice |
| 3 | `trenchbroom` verb group: args, help, exit codes, `main.rs` help and dispatch | integrating executor | 1 | done: `tests/trenchbroom_cli.rs` |
| 4 | Install: user folder, folder name, shipped list, config and FGD generation, marker, survey and refusals, step plan, apply with links or copies, preferences, report, dry-run | integrating executor | 1, 2, 3 | done: `trenchbroom::install_tests` (30 tests), module units |
| 5 | Docs, bundle README, changelog, grep gates | integrating executor | 4 | done: `trenchbroom::docs_tests`, `sdk_dist::readme` README gate |
| 6 | Preflight, review panel, fixes | integrating executor | 5 | |
