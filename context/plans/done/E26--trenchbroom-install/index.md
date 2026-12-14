# E26--trenchbroom-install

Brief · compact · Epic 26 · reads: `context/lib/build_pipeline.md` §The project marker, §Custom FGD, §Map editing (Editor row) · `docs/level_design.md` §Setting Up TrenchBroom · `context/plans/done/sdk-dist-production-contract.md` · read at 2aed80523

**Sequence:** lands before `E26--map-cli-face-edits`, which reads this brief's `[trenchbroom.face_defaults]` through its reader.

## Problem
Owner-requested capability (2026-12-13), basis an observed workaround. Installing the SDK's TrenchBroom game is a manual copy with hand edits (`docs/level_design.md`), repeated after every SDK update; an author's own entity classes live in an FGD copy that the next update replaces. One game team wrote its own setup script for all of it, plus a texel scale for new brush faces kept as a constant in the script. Two projects on one machine both installing as `Postretro` overwrite each other's game folder and game path. When done, `postretro trenchbroom install` sets up TrenchBroom for the project it runs in, on macOS, Windows and Linux, from the SDK's game files and the project's `postretro.toml`. A project's face defaults then live once, in `postretro.toml`, read by the install and by `postretro map` alike.

## Decisions
- **One command:** `postretro trenchbroom install`, a group like `postretro map`, so later verbs join it (owner). It runs in a project: it walks up to `postretro.toml`, takes `--project` and `--manifest`, and finds `sdk/TrenchBroom/` under the install root (`--install-root` from a checkout), as `run` does. `--trenchbroom-dir <dir>` names TrenchBroom's user folder, for portable installs and tests. `--dry-run` prints every planned write and writes nothing. A second run with unchanged inputs writes nothing and says so.
- **The `[trenchbroom]` table** in `postretro.toml`, owned by this brief, with one reader that `postretro map` also calls. Only the tool reads it; the engine learns nothing about `postretro.toml` (sdk-dist-production-contract D9).
  - `game`: the TrenchBroom game name, default `Postretro`, so existing maps headed `// Game: Postretro` keep opening (owner). Not the package name: that slug places players' saves, and every SDK starter shares `postretro-sdk`; a game name is a display name an author may change without moving anyone's saves.
  - `definitions`: project-relative FGD paths whose classes join Postretro's (owner). A path outside the project, or a file that does not exist, refuses.
  - `[trenchbroom.face_defaults]`: `scale` (two numbers, neither zero), `offset` (two numbers), `rotation` (a number), three of the keys of TrenchBroom's `faceattribs.defaults`; strictness refuses the rest (owner). A table named after TrenchBroom, since its values are TrenchBroom's own settings; `[map.*]` stays for the map tool's own rules. This settles where editor settings live, part of `context/research/map-editor-cli.md` §9 decision 5.
  - A value of the wrong shape refuses, naming the key.
- **The manifest is strict.** An unknown table or key anywhere in `postretro.toml`, `[package]` and `[[recipes]]` included, refuses by name with a close match, in every command that reads it: a misspelled `[trenchbrom]` would otherwise drop a project back to defaults without a word. Pre-stable, so the break carries no compatibility shim. `refs`, which today skips a project's scripts when the project does not open, refuses with the reader's message. Map edits read the manifest from `E26--map-cli-face-edits` on.
- **The generated game config** is the SDK's `GameConfig.cfg` with `name` set to `game`, `filesystem.searchpath` to the project's mod, `entities.definitions` to `postretro.fgd` alone, and `faceattribs.defaults` to the face defaults when the project sets them. Every other field, `version` included, stays as the SDK wrote it: TrenchBroom 2026.2 reads version 9 only.
- **TrenchBroom's game folder** is `<user folder>/games/<game>`, the game name with every character outside ASCII letters, digits, `-` and `_` dropped; a name left empty refuses. User folder per platform: macOS `~/Library/Application Support/TrenchBroom`, Windows `%APPDATA%\TrenchBroom`, Linux `~/.TrenchBroom`.
  - TrenchBroom loads one entity definition file per map, chosen from `entities.definitions`; a new map takes the first. So the game folder's `postretro.fgd` carries every class. With no `definitions`, it links to the SDK's FGD. With `definitions`, it is generated: it `@include`s the SDK's FGD, linked in as `postretro-sdk.fgd`, then each project FGD, linked in under its own file name, as TrenchBroom's shipped Daikatana game includes a common FGD. A map that pins nothing, or pins `postretro.fgd`, gets the project's classes.
  - The SDK's FGD, each project FGD and `assets/` are linked to their sources, so FGD edits reach TrenchBroom without a re-run; where the platform refuses a link, the install copies and the report says which entries are copies that go stale until the next run (owner). The generated config and a generated `postretro.fgd` are never linked.
  - A project FGD whose file name is `postretro.fgd` or `postretro-sdk.fgd`, or two with one file name, refuses.
  - A `game` that names a game TrenchBroom 2026.2 ships with refuses, even under `--force`: a user folder of that name shadows the shipped game for every map.
- **One project per game folder.** The install writes a marker in the game folder naming the project's root, its manifest path and the game name. It refuses when the folder holds another project's marker, naming both, and when it holds files but no marker, such as a manual install. Each refusal names two ways on: set `[trenchbroom] game` to install beside it, or pass `--force` to adopt the folder for this project. A marker whose recorded manifest no longer exists, a moved project, is adopted with a note. Another folder under `games/` declaring the same `name` refuses even under `--force`, naming it: TrenchBroom loads both and picks one unpredictably, and the install never touches a folder not its own.
- **The install writes only its own entries:** the config, a generated `postretro.fgd`, the links or copies, the marker. It never deletes or rewrites anything else in the folder, TrenchBroom's compilation and engine profiles above all, even under `--force`. It never writes through a link into its target: an entry that links elsewhere is unlinked before the install writes there. A game folder that is itself a link, as the manual install allowed, refuses like any folder without a marker; `--force` makes it a real folder and copies the two profile files across from the link's target.
- **A renamed `game`.** A folder under `games/` whose marker names this project under its former name loses the install's own entries and marker; anything else in it stays. The former `Games/<old>/Path` key goes. Maps headed with the former name then open TrenchBroom's game dialog rather than the stale game.
- **The game path preference.** `Games/<game>/Path` in TrenchBroom's `Preferences.json` becomes the absolute path of the project's `content/`, the folder holding the mod. Every other key is kept. The write is atomic. A `Preferences.json` that does not parse refuses; a missing one is created.
- **TrenchBroom running.** The install writes, then warns while TrenchBroom runs, with the map editor's detection: TrenchBroom reads game configs only at startup, and reloads `Preferences.json` only when the file existed at its startup, so the author restarts it and re-runs the install if the game path did not take. Warning, not refusal, as map writes do.
- **Docs.** `docs/level_design.md` §Setting Up TrenchBroom becomes the command, the `[trenchbroom]` keys, the `// Game:` header a project's maps carry, and re-running after an SDK update or a `postretro.toml` change. `docs/level_design.md`'s note on adding entity classes says to list their FGD under `definitions`. `docs/modding.md` lists the command and drops its manual install steps. The generated bundle README and `docs/external-projects.md` §Upgrading the install drop the manual copy. `docs/changelog.md` gives the upgrade step, and says `postretro.toml` now refuses unknown keys, so an author removes any key a refusal names. Every command shown runs from a bundle. Promotion rewrites `build_pipeline.md` §Custom FGD's rule that a project shipping its own config carries the same tags.
- **Non-goals.**
  - An uninstall verb, and a staleness check: later verbs of the group.
  - Compilation and engine profiles: TrenchBroom keeps them per game folder, and the author sets them.
  - Project tags, texture excludes or any config field beyond the `[trenchbroom]` keys: the SDK's apply to every project until one needs its own.
  - Reading anything back from TrenchBroom's folder in any other command: `postretro map` output stays the same on every machine (`E26--map-cli-face-edits`).

### Agent surface
Normative for the command, flags and `postretro.toml` keys. `// Proposed design`.

```toml
# postretro.toml
[trenchbroom]
game = "My Game"
definitions = ["tools/my_game.fgd"]

[trenchbroom.face_defaults]
scale = [2, 2]
offset = [0, 0]
rotation = 0
```

```sh
postretro trenchbroom install --dry-run
postretro trenchbroom install
```

## Acceptance

### Automated
Each row runs against a temporary `--trenchbroom-dir`.
- [ ] A project with every `[trenchbroom]` key: the game folder holds a config whose `name`, `searchpath` and `faceattribs.defaults` are the project's, whose `entities.definitions` is `postretro.fgd` alone, and whose every other field equals the SDK config's, `version` 9 included; a generated `postretro.fgd` that `@include`s `postretro-sdk.fgd` and the project FGD; links to the SDK's FGD as `postretro-sdk.fgd`, to the project FGD and to `assets/`; and a marker naming the project's root, manifest and game.
- [ ] A project with no `definitions`: the game folder's `postretro.fgd` links to the SDK's FGD, and no `postretro-sdk.fgd` is written.
- [ ] A project with no `[trenchbroom]` table installs a game named `Postretro` in folder `Postretro`, with no `faceattribs.defaults`.
- [ ] `game = "My Game!"` installs to folder `MyGame`; `game = "!!"` refuses; `game = "Générique"` installs to folder `Gnrique`. A `game` naming a game TrenchBroom 2026.2 ships with refuses, with or without `--force`.
- [ ] `Preferences.json` with other keys: after install, `Games/<game>/Path` is the project's absolute `content/` and every other key is unchanged. A missing file is created. A file that does not parse refuses and is left as it was.
- [ ] A second run with unchanged inputs writes nothing and reports so; after a `face_defaults` change it rewrites only the config.
- [ ] `--dry-run` lists every write the run would make and leaves the folder byte-identical.
- [ ] A game folder holding another project's marker refuses, names both, and names `[trenchbroom] game` and `--force`; with `--force` the marker names this project. Another folder whose config declares the same `name` refuses and names it, with or without `--force`, and is left as it was.
- [ ] A marker whose recorded manifest no longer exists is adopted without `--force`, and the report notes it. A marker naming a project opened with `--manifest other.toml`, whose manifest still exists, refuses another project as any marker does.
- [ ] After `game` changes from `A` to `B` and back to `A`, with profiles left in folder `A`, the run refuses and names `--force`; with `--force` both profile files keep their bytes.
- [ ] A manual install with `CompilationProfiles.cfg` and `GameEngineProfiles.cfg` and no marker refuses and names `--force`; with `--force` the install writes its entries and both profile files keep their bytes.
- [ ] A game folder that is a link to an SDK `sdk/TrenchBroom/` holding both profile files refuses and names `--force`. With `--force` it becomes a real folder holding the install's entries and copies of both profile files, and every file under the link's former target keeps its bytes.
- [ ] A game folder whose `GameConfig.cfg` and `postretro.fgd` are links into an SDK `sdk/TrenchBroom/`: with `--force`, the folder holds the generated config and the install's own links, and every file under the SDK tree keeps its bytes (research P1).
- [ ] After `game` changes from `A` to `B`: folder `B` holds the install; folder `A` keeps only what the install did not write; `Games/A/Path` is gone and `Games/B/Path` is set.
- [ ] After `game` changes from `A` to `B` where folder `B` holds another project's marker, the run refuses, and folder `A` and `Games/A/Path` are as they were; `--dry-run` of a rename that would proceed lists `A`'s removals (research P9).
- [ ] After `game` changes from `My Game` to `MyGame`, folder `MyGame` holds the install, `Games/My Game/Path` is gone, and `Games/MyGame/Path` is set (research P10).
- [ ] After `game` changes from `A` to `B` with folder `A`'s entries linked, every file under the SDK's `sdk/TrenchBroom/` and every project FGD keeps its bytes (research P11).
- [ ] `game = "Half-Life"` (a shipped name) and `game = "Half Life"` (a shipped folder, ignoring case) each refuse, naming the shipped game (research P12).
- [ ] `refs` on a map with no `postretro.toml` above it lists its refs without mod scripts, as before (research P8).
- [ ] One project installed by walk, then by a relative `--project` with `..`, then through a linked path: no run refuses, and the marker and the game path hold the canonical project root (research P2).
- [ ] A run made to fail after its first write into a new game folder: the next run completes without `--force`. A run made to fail before the preference write leaves `Preferences.json` byte-identical (research P3).
- [ ] `--dry-run` against a folder holding another project's marker refuses as the run would, with the same exit status, and writes nothing (research P4).
- [ ] A relative `--trenchbroom-dir` installs into that folder under the working directory, and every path written is absolute (research P5).
- [ ] A `definitions` entry with `\`, an absolute path or `..` refuses and names it. An entry that is a link inside the project to a file outside it installs (research P6).
- [ ] A project FGD named `postretro.fgd` or `postretro-sdk.fgd`, two FGDs with one file name, or a missing FGD refuses and names the entry.
- [ ] An install root without `sdk/TrenchBroom/GameConfig.cfg` refuses, naming the path and `--install-root`, and writes nothing.
- [ ] With linking made to fail, each linked entry is copied and the report lists the copies.
- [ ] `[trenchbroom] gmae = "x"`, `[trenchbroom.face_default]`, a top-level `[trenchbrom]` and an unknown `[package]` key each refuse by name with a close match, in `trenchbroom install`, `postretro run` and `refs`. `scale = [2]` and `scale = [0, 2]` refuse naming the key. A manifest with only known keys reads as before.
- [ ] `mod_root = "content/dev"` still refuses with the message naming `mod = "dev"`. `mod_roo` refuses with a close match that is not `mod_root` (research P7).
- [ ] With TrenchBroom detected running, install writes, then warns to restart TrenchBroom and re-run if the game path did not take; with detection unavailable, it says so.
- [ ] `postretro --help` lists `trenchbroom install`. `postretro trenchbroom` with no verb, or an unknown verb, prints usage and exits 2; with `--help` it prints usage and exits 0.
- [ ] The user folder resolves to the per-platform path on each OS the test runs on.
- [ ] The engine binary and `prl-build` read no `[trenchbroom]` key (grep gate).
- [ ] Every command in `docs/level_design.md` runs from a bundle and passes its test. `docs/modding.md` names the command and holds no manual install steps; `docs/changelog.md` gives the upgrade step and the strict-manifest note; the generated bundle README and `docs/external-projects.md` name no manual copy of `sdk/TrenchBroom/` (grep gate).

### Manual
- [ ] Owner, TrenchBroom 2026.2 on macOS: after install and a restart, the project's game is listed with its name; a new map opens with textures from the mod; see-through volumes draw; a class from a project FGD is in the entity browser; a new brush takes the project's face scale.
- [ ] Owner, on Windows without symlink rights: install copies, reports the copies, and TrenchBroom opens the game.
- [ ] Two projects with different `game` names installed on one machine each open their own maps with their own textures.

## Path
- Seams: `crate::project` (walk, `--project`, `--manifest`; `rebase` keeps `..`, so canonicalise); `crate::engine_trees::resolve` for `sdk/`; `crate::manifest` for the one reader (strictness over the whole manifest is new, and `manifest::tests::ignores_unrelated_package_keys` inverts; the recipe path rule serves `definitions`); `map::editor` (TrenchBroom detection, private to `map`: lift `Detector` and `Detection`, and write the install's own notice); `refs` (skips scripts when `Project::discover` fails); `main.rs` `HELP` and dispatch; `map::execute` (verb-group precedent); `sdk_dist::readme` (the bundle README text).
- No symlink or junction code exists in the workspace. On Windows a directory junction needs no rights and may serve `assets/`; a file link needs Developer Mode, so FGDs fall back to copies.
- First slice: the manifest reader with its refusals, since `E26--map-cli-face-edits` waits on it.

## Open questions
- Whether TrenchBroom 2026.2 follows a symlinked FGD and `assets/`, a Windows junction for `assets/`, and an `@include` of a linked FGD; whether it reads an absolute path in `entities.definitions`; and the path separator it writes for `Games/<game>/Path` on Windows — **delegated**: test on each platform; where a link fails, copy; record each result in the plan of record.
- The games TrenchBroom 2026.2 ships with — **delegated**: read its bundled `games/` folder, fix the list in code, record it.
