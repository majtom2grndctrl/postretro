# E26--trenchbroom-install — research

Read at 2aed80523, 2026-12-13. TrenchBroom source read at tag v2026.2 unless noted.

## TrenchBroom

| Fact | Source | Confidence |
|---|---|---|
| User folder: macOS and Windows from Qt `AppDataLocation` (`~/Library/Application Support/TrenchBroom`, `%APPDATA%\TrenchBroom`); Linux `~/.TrenchBroom`, not XDG; portable mode `<app dir>/config` | `SystemPaths::userDataDirectory`, `userGamesDirectory` | high Linux, med-high others |
| Bundled games are read too; a user game at the same relative path wins | `AppController`, `VirtualFileSystem` mount order | med |
| The config file must be named `GameConfig.cfg`, found by recursive search | `GameManager::loadGameInfos` | high |
| A game's identity is its config's `name`: the `// Game:` match, the preference key, the lookup. The folder name only names the per-game profile folder | `GameManager`, `GameInfo` | high |
| Two folders declaring one `name` both load; the lookup takes the first after an unstable sort, so the winner is unspecified | `GameManager::gameInfo` | med |
| Game path preference: flat JSON `<user folder>/Preferences.json`, key `Games/<name>/Path`; also `Games/<name>/Default Engine` | `GameInfo::makeGameInfo`, `QPreferenceStoreUtils` | high |
| Compilation and engine profiles live in `games/<folder>/CompilationProfiles.cfg` and `GameEngineProfiles.cfg` | `GameInfo` | high |
| TrenchBroom caches `Preferences.json`, watches it and reloads on change (only if it existed at startup), writes the whole cache with a lock file, instantly on macOS | `PreferenceManager`, `QPreferenceStoreDelegate` | high |
| A `Preferences.json` that does not parse disables preference reads and writes, with a dialog | `QPreferenceStoreDelegate` | high |
| Game configs load once at startup; no reload action | `AppController::initializeGameManager` | med |
| A map whose `// Game:` names no installed game opens TrenchBroom's game and format dialog | `MapHeader`, `AppController::detectOrQueryGameAndFormat` | high |
| v2026.2 accepts config `version` 9 only; master and 2026.3-RC1 accept 9 and 10 | `ParseGameConfig::checkVersion` | high |
| `faceattribs.defaults` keys in v2026.2: `offset` (2), `scale` (2, ignored unless length 2), `rotation`, plus surface fields and `materialName` | `parseFaceAttribsConfig` | high |
| Symlinked game folder, FGD and `assets/` resolve on POSIX: the directory walk follows links. Not run; no TrenchBroom test covers it | `DiskIO` (`Disk::find`) | med |
| Windows: a directory junction needs no rights; a file symlink needs Developer Mode or admin | MSVC `std::filesystem` behaviour, not TrenchBroom code | low |

## Tool today

| Fact | Symbol |
|---|---|
| Commands register in a hand-written match; help is one `HELP` text | `main.rs` `try_main`, `HELP` |
| `postretro map` is the only verb group | `map::execute` |
| Project lookup: walk up for `postretro.toml`, `--project`, `--manifest` | `crate::project` |
| SDK trees resolve under the install root; `--install-root` from a checkout | `crate::engine_trees` |
| Manifest: `[package] name, mod`, `[[recipes]]`; unknown keys ignored | `crate::manifest` (`RawManifest`, `RawPackage`) |
| TrenchBroom process detection, warn-not-refuse on map writes | `map::editor` |
| No workspace code creates symlinks or junctions, or writes TrenchBroom preferences | — |
| Nothing in the engine, compiler or tool reads a map's `// Game:` line | — |

## Precedent: a game team's setup script

Writes `<user folder>/games/<GameDir>/GameConfig.cfg` from the SDK's: renamed, `searchpath` set to the project's mod, `faceattribs.defaults.scale` from a constant. Links `postretro.fgd`, `assets/` and older `models/`, copying where Windows refuses a link. Sets `Games/<name>/Path` to the project's `content/`, backing up `Preferences.json`. Refuses while TrenchBroom runs unless `--force`. Takes `--trenchbroom-dir`. Its game folder is the game name with spaces removed.

## Pins

| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| P1 | A real game folder whose `GameConfig.cfg` and `postretro.fgd` are links into an SDK's `sdk/TrenchBroom/` (the owner's machine today) | each such entry is unlinked before the install writes its own entry there | link targets keep their bytes; the folder holds the generated config and the install's links |
| P2 | One project opened by walk, by a relative `--project` with `..`, and through a linked path | the root is canonicalised before the marker is compared or written, and before the game path is written | each run treats the folder as its own; marker and `Games/<game>/Path` hold the canonical root |
| P3 | An install stopped partway through a new game folder | the marker is written before any other entry; `Preferences.json` last | the next run completes without `--force`; a stop before the preference write leaves `Preferences.json` as it was |
| P4 | `--dry-run` against a folder the run would refuse | every refusal check runs before the plan prints | same refusal and exit status as without `--dry-run`; nothing written |
| P5 | `--trenchbroom-dir` given relative | resolved against the working directory, as `--project` is, before any path is written | marker and game path hold absolute paths |
| P6 | `definitions` entries `tools\x.fgd`, `/abs/x.fgd`, `../x.fgd`, and `tools/x.fgd` that links outside the project | containment judged on the entry as written, by the recipe path rule | the first three refuse, naming the entry; the link installs |
| P7 | `[package]` carrying `mod_root = "content/dev"`, or `mod_roo = "dev"` | the retired-key check runs before the unknown-key check; close matches come from live keys only | `mod_root` keeps its migration message; `mod_roo` never suggests `mod_root` |
| P8 | `refs` on a map with no `postretro.toml` above it, and on a map whose project's manifest refuses | only a manifest that is found and does not read refuses; no manifest found is a skip, as today | the first lists refs without mod scripts; the second refuses with the reader's message |
| P9 | `game` changes from A to B, and folder B refuses | every refusal check for B runs before folder A or `Preferences.json` is touched; `--dry-run` lists A's removals with the writes | folder A and `Games/A/Path` are as they were; the run refuses as it would for B alone |
| P10 | `game` changes from `My Game` to `MyGame`, one folder `MyGame` | the marker records the game name as well as the root; a former folder is one whose recorded name differs and whose folder is not the current one | `MyGame` keeps the install with its config rewritten; `Games/My Game/Path` goes; `Games/MyGame/Path` is set |
| P11 | `game` changes from A to B; folder A holds linked `postretro.fgd`, a linked project FGD and a linked or junctioned `assets/` | each link is removed as a link, never by walking into its target | every file under the SDK tree and the project keeps its bytes |
| P12 | `game = "Half-Life"`, and `game = "Half Life"` | the shipped list holds each shipped game's name and folder; `game` refuses when it equals a shipped name, or its folder equals a shipped folder ignoring case | both refuse, naming the shipped game |
