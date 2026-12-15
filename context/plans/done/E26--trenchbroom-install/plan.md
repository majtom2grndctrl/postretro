# E26--trenchbroom-install — plan of record

mode: compact
status: done (landed 2026-12-14; M1 partly passed, M2 Windows and the in-editor halves of M1 and M3 outstanding)
read at: 68b5c007

## Corrections
- Source unchanged under `crates/`, `sdk/` and `docs/` between the brief's `2aed80523` and `68b5c007`; the Decision reads stand.
- TrenchBroom's bundled games live under `app/TrenchBroom/resources/games/` at v2026.2, not `app/resources/games/`. No Decision depends on the path.
- Research P3 says `Preferences.json` is written last. On a rename it is now followed by the marker taking the new name and the former folder's cleanup, so a run stopped before the preference still records the former name whose key goes (P10). Same meaning: a stop before the preference leaves the file byte-identical.
- `Generic`'s shipped `GameConfig.cfg` uses bare keys (`version: 9`, `name: "Generic"`), so a user folder's config is not always JSON. The same-`name` scan reads a strict JSON config and falls back to the first top-level `name` key; a config that yields no name declares none.

## Delegated answers
- Shipped games at v2026.2, name (folder): `D-Day Normandy` (`DDayNormandy`), `Daikatana`, `Digital Paint: Paintball 2` (`DigitalPaintball2`), `Generic`, `Half-Life` (`Halflife`), `Heretic 2` (`Heretic2`), `Hexen 2` (`Hexen2`), `Kingpin`, `Neverball`, `Quake`, `Quake 2` (`Quake2`), `Quake 3` (`Quake3`), `Quetoo`, `SoF`, `Wrath`. Read from each `GameConfig.cfg`'s `name` at tag v2026.2; fixed in `trenchbroom::shipped`.
- `@include` in an FGD resolves against the including file's folder and refuses an absolute path or one leaving the base folder by `..`, judged lexically; the file opens through the OS, so a symlinked include target is followed (`FgdParser::handleInclude`). The generated `postretro.fgd` includes sibling names only.
- `Games/<game>/Path`: the key joins with `/` on every platform (`pathAsGenericQString`); the value is the native path string, `\` on Windows (`pathAsQString` uses `wstring()`). The install writes the key with `/` and the value with the host's separator.
- TrenchBroom locks `Preferences.json` with a `Preferences.json.lck` `QLockFile` while it reads or writes. The install does not take that lock; it warns while TrenchBroom runs, as the brief decides.
- `edit` verbs (`map::verbs::edit::refs::guard`) keep skipping mod scripts when the manifest does not read: the brief moves map edits onto the manifest in `E26--map-cli-face-edits`, and only `refs` refuses here.
- Whether TrenchBroom follows a symlinked FGD, `assets/` and a Windows junction, and reads the generated config: not runnable here (no TrenchBroom, no macOS or Windows host). Owner manual rows 1–2 carry it; source reading says POSIX links resolve (`Disk::openFile`, the research's `Disk::find`).

## AC-to-proof

Tests named `trenchbroom::…` and `manifest::…` are `postretro-cli` unit tests; `tests/trenchbroom_cli.rs` runs the binary. Every install test runs against a temporary `--trenchbroom-dir`. Results at the final review-fix commit: `cargo test -p postretro-cli` runs 855 unit tests plus every integration target, all passing, and `cargo test -p xtask` passes; `cargo fmt --check`, workspace clippy `-D warnings`, clippy `-D warnings` for `x86_64-pc-windows-gnu` (the `#[cfg(windows)]` junction and path code type-check) and `cargo check --release` pass. The full workspace `cargo test --no-fail-fast` passed at preflight (20568 tests) before the review fixes, which touch only `postretro-cli` and `docs/`.

| AC | Proof | Status | Result |
|---|---|---|---|
| A1 every key → config, generated FGD, links, marker | `trenchbroom::install_tests::install_with_every_key_writes_config_fgd_links_and_marker` | achievable as stated | pass |
| A2 no `definitions` → FGD links SDK, no `postretro-sdk.fgd` | `trenchbroom::install_tests::install_without_definitions_links_the_sdk_fgd` | achievable as stated | pass |
| A3 no table → `Postretro`, no defaults | `trenchbroom::install_tests::install_without_a_table_installs_postretro` | achievable as stated | pass |
| A4 folder sanitising, empty refuses, shipped refuses under `--force` | `trenchbroom::install_tests::game_folder_drops_characters_and_an_empty_or_shipped_name_refuses` | achievable as stated | pass |
| A5 `Preferences.json` keep/create/unparseable | `trenchbroom::install_tests::preferences_keep_other_keys_create_a_missing_file_and_refuse_one_that_does_not_parse` | achievable as stated | pass |
| A6 second run writes nothing; face change rewrites only config | `trenchbroom::install_tests::second_run_writes_nothing_and_a_face_defaults_change_rewrites_only_the_config` | achievable as stated | pass |
| A7 `--dry-run` lists every write, folder byte-identical | `trenchbroom::install_tests::dry_run_lists_every_write_and_writes_nothing` | achievable as stated | pass |
| A8 foreign marker / same `name` elsewhere | `trenchbroom::install_tests::foreign_marker_refuses_naming_both_and_force_takes_the_folder`, `another_folder_declaring_the_name_refuses_even_under_force` | achievable as stated | pass |
| A9 moved-project marker adopted; `--manifest other.toml` marker refuses | `trenchbroom::install_tests::marker_of_a_moved_project_is_adopted_with_a_note`, `marker_of_another_manifest_in_the_same_folder_refuses` | achievable as stated | pass |
| A10 A→B→A with profiles refuses, `--force` keeps profiles | `trenchbroom::install_tests::renamed_back_to_a_folder_holding_profiles_refuses_and_force_keeps_them` | achievable as stated | pass |
| A11 manual install refuses, `--force` keeps profiles | `trenchbroom::install_tests::manual_install_refuses_and_force_keeps_its_profiles` | achievable as stated | pass |
| A12 linked game folder refuses; `--force` real folder + profile copies | `trenchbroom::install_tests::linked_game_folder_refuses_and_force_makes_a_real_folder_with_profile_copies` | achievable as stated | pass |
| A13 P1 linked config and FGD into SDK | `trenchbroom::install_tests::linked_entries_into_the_sdk_are_replaced_not_written_through` | achievable as stated | pass |
| A14 rename A→B | `trenchbroom::install_tests::rename_moves_the_install_and_the_game_path` | achievable as stated | pass |
| A15 P9 rename into a refusing B | `trenchbroom::install_tests::rename_into_a_refusing_folder_touches_nothing_and_dry_run_lists_the_removals` | achievable as stated | pass |
| A16 P10 `My Game` → `MyGame` | `trenchbroom::install_tests::rename_within_one_folder_moves_the_game_path`, `rename_within_one_folder_stopped_at_the_preference_finishes_next_run` | achievable as stated | pass |
| A17 P11 rename leaves link targets | `trenchbroom::install_tests::rename_removes_links_as_links` | achievable as stated | pass |
| A18 P12 `Half-Life`, `Half Life` | `trenchbroom::install_tests::shipped_game_names_and_folders_refuse_even_under_force` | achievable as stated | pass |
| A19 P8 `refs` with no manifest | `tests/trenchbroom_cli.rs::refs_on_a_map_outside_any_project_lists_its_refs` | achievable as stated | pass |
| A20 P2 walk, `..`, linked path | `trenchbroom::install_tests::one_project_by_three_paths_is_one_project` | achievable as stated | pass |
| A21 P3 stop after first write; stop before prefs | `trenchbroom::install_tests::stopped_run_completes_without_force_and_leaves_preferences_alone`, `trenchbroom::install_tests::rename_across_folders_stopped_at_the_preference_finishes_next_run` | achievable as stated | pass |
| A22 P4 dry-run refuses alike | `trenchbroom::install_tests::dry_run_refuses_as_the_run_would`, `trenchbroom::install_tests::games_that_is_a_file_refuses_and_dry_run_refuses_alike` | achievable as stated | pass |
| A23 P5 relative `--trenchbroom-dir` | `trenchbroom::install_tests::relative_trenchbroom_dir_installs_under_the_working_directory` | achievable as stated | pass |
| A24 P6 `definitions` path rule; link out of project installs | `manifest::trenchbroom::tests::a_definition_outside_the_project_refuses_naming_it`, `trenchbroom::install_tests::definition_linking_outside_the_project_installs` | achievable as stated | pass |
| A25 reserved / duplicate / missing FGD names | `trenchbroom::install_tests::reserved_duplicate_or_missing_definitions_refuse_naming_the_entry` | achievable as stated | pass |
| A26 install root without the SDK config | `trenchbroom::install_tests::install_root_without_the_sdk_config_refuses_and_writes_nothing` | achievable as stated | pass |
| A27 linking fails → copies listed | `trenchbroom::install_tests::failed_links_copy_and_the_report_lists_the_copies`, `trenchbroom::install_tests::a_recopied_source_leaves_the_next_run_up_to_date` | achievable as stated | pass |
| A28 strict manifest in install, `run`, `refs`; shape refusals | `manifest::strict::tests::*`, `manifest::trenchbroom::tests::a_value_of_the_wrong_shape_refuses_naming_the_key`, `trenchbroom::install_tests::install_reads_a_strict_manifest`, `tests/trenchbroom_cli.rs::every_command_reading_the_manifest_refuses_an_unknown_key_with_its_close_match` | achievable as stated | pass |
| A29 P7 `mod_root`, `mod_roo` | `manifest::tests::the_retired_key_check_runs_before_strictness`, `manifest::strict::tests::close_matches_come_from_live_keys_only` | achievable as stated | pass |
| A30 detection warns / unavailable note | `trenchbroom::install_tests::install_notice_warns_while_trenchbroom_runs_and_notes_unavailable_detection` | achievable as stated | pass |
| A31 help and exit statuses | `tests/trenchbroom_cli.rs::help_lists_the_verb_group_and_usage_errors_exit_two` | achievable as stated | pass |
| A32 per-platform user folder | `trenchbroom::games::tests::user_folder_resolves_per_platform` | achievable as stated | pass on Linux and macOS (local run, 2026-12-13); the Windows arm runs only there (owner M2) |
| A33 engine and `prl-build` read no `[trenchbroom]` | `trenchbroom::docs_tests::engine_and_compiler_read_no_trenchbroom_table` | achievable as stated | pass |
| A34 docs commands and grep gates | `trenchbroom::docs_tests::*`, `sdk_dist::readme::tests::readme_sets_trenchbroom_up_with_the_command_not_a_copy` | achievable as stated | pass |
| M1 owner, macOS TrenchBroom 2026.2 | owner, in-editor | manual | partly passed (owner, 2026-12-13): after a real `--force` install over the owner's hand-made `Postretro` folder and a restart, the game is listed, a new map shows the mod's textures, and volumes draw see-through. Outstanding: a class from a project FGD and a new brush taking the project's face scale, which need a project that sets them |
| M2 owner, Windows without symlink rights | owner, in-editor | manual | outstanding; the junction code type-checks for Windows but has not run there |
| M3 two projects on one machine | owner, in-editor | manual | install side passed on a copy of the owner's TrenchBroom folder (2026-12-13): a second project under the default name refuses naming the first, and as `Project B` installs beside it with its own `Games/Project B/Path` and face defaults while the first stays up to date. Outstanding: both games open in the editor |

### Local verification (macOS, 2026-12-13)

Intel Mac, APFS, on `claude/happy-gates-llerqp` with `main` merged in.
- `cargo test -p postretro-cli`: 853 unit tests plus every integration target pass; the 8 ignored are measurements and owner-save style fixtures that predate this branch.
- `cargo run -p xtask -- sdk-check` passes (622 s): the relocated bundle bakes, boots headless and packages the fixture project with no cargo and no `--install-root`.
- The built `postretro` against a copy of the owner's TrenchBroom folder (a hand-made `Postretro` with `GameConfig.cfg` and `postretro.fgd` linked into the checkout's `sdk/`, a linked game of another checkout, a third project's game): the hand-made folder refuses naming both remedies (A11); `--force --dry-run` leaves the folder byte-identical (A7); `--force` writes the marker, the config and the `assets` link, keeps `GameEngineProfiles.cfg`, and replaces the linked config without writing through it, the checkout's `sdk/` unchanged (A13); the config differs from the SDK's only in `searchpath`; a second run writes nothing (A6); a misspelled `[trenchbroom.face_default]` refuses with its close match (A28).
- The same run on the owner's real folder: three writes, profiles kept, `Preferences.json` byte-identical, since `Games/Postretro/Path` already named the checkout's `content/`.

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Strict manifest reader with close matches, `[trenchbroom]` table and shape refusals; `refs` refuses a found manifest that does not read | integrating executor | — | done: `manifest::{strict,trenchbroom}` units, `tests/trenchbroom_cli.rs` |
| 2 | Lift TrenchBroom detection out of `map::editor` | integrating executor | — | done: `editor_process.rs`; `map::editor` keeps the map write notice |
| 3 | `trenchbroom` verb group: args, help, exit codes, `main.rs` help and dispatch | integrating executor | 1 | done: `tests/trenchbroom_cli.rs` |
| 4 | Install: user folder, folder name, shipped list, config and FGD generation, marker, survey and refusals, step plan, apply with links or copies, preferences, report, dry-run | integrating executor | 1, 2, 3 | done: `trenchbroom::install_tests` (30 tests), module units |
| 5 | Docs, bundle README, changelog, grep gates | integrating executor | 4 | done: `trenchbroom::docs_tests`, `sdk_dist::readme` README gate |
| 6 | Preflight, review panel, fixes | integrating executor | 5 | done: three review rounds, below |

## Review loop

- Round 1, full panel (two tracers, two contract verifiers, adversarial tester on opus; hygiene and drift on sonnet). Acted on:
  - Docs: the changelog moved FGD classes after `--force`, which replaces `postretro.fgd`; `postretro map` was said to read `face_defaults`; the `--force`, rename and exit-status wording did not match.
  - Strictness: `[recipe]` suggested `[recipes]`, a spelling the reader refuses.
  - Install: a case-only definition rename deleted its own new link; a linked game folder was planned through the link; marker order on that path; an interrupted rename kept the former key; copy order broke "up to date"; a failed link could copy through a link; link sources inside the game folder; errors other than not-found read as absent; names the folder, key or marker cannot hold; leftover scratch files; preferences read long before writing; a partial run's report; Windows junction quoting.
- Round 2, one opus pass on the fix diff (tracer and adversarial lenses). Acted on: case fold as file systems fold; `cmd /D /V:OFF`; a former config's declared name; copies settled before a stop at the preference; device names; the link-source check limited to what the run removes or replaces; `resolved()` canonicalising; five tests strengthened, four added.
- Round 3, one opus pass on the round-2 diff. Acted on: the fold maps one character to one (`ß` stays itself); a shipped game's or another folder's declared name is never removed.
- Deliberately left:
  - Unicode normalization (NFC and NFD name one file on APFS): needs a new dependency.
  - Case-insensitive mounts on Linux and case-sensitive APFS: case follows the host OS.
  - No lock against two concurrent runs: copies go through scratch and rename, so neither writes through a link.
  - An SDK nested in a non-entry subfolder of the game folder: contrived.
  - Scratch files from a killed run stay: they are litter to the folder check.
  - Whether TrenchBroom on Windows rewrites `Games/<game>/Path`, and whether `read_link` on a junction equals the canonical target: owner row M2.
