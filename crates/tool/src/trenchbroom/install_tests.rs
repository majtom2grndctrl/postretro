//! `trenchbroom install` against a temporary SDK, project and TrenchBroom
//! user folder.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::editor_process::{Detection, Detector};

use super::apply::{Linker, SystemLinker};
use super::install::{Output, Seams, execute};
use super::marker::{MARKER_FILE, Marker};
use super::plan::display_path;

const SDK_CONFIG: &str = include_str!("../../../../sdk/TrenchBroom/GameConfig.cfg");
const SDK_FGD: &str = "@PointClass = light : \"Light\" []\n";
const PROFILE: &str = "{ \"profiles\": [ \"mine\" ] }\n";

struct Quiet;

impl Detector for Quiet {
    fn detect(&self) -> Detection {
        Detection::NotRunning
    }
}

struct Fixed(Detection);

impl Detector for Fixed {
    fn detect(&self) -> Detection {
        self.0
    }
}

/// Refuses every link, as Windows without symlink rights does.
struct NoLinks;

impl Linker for NoLinks {
    fn link(&self, _: &Path, _: &Path, _: bool) -> io::Result<()> {
        Err(io::Error::other("links refused"))
    }
}

/// An SDK install, a project and a TrenchBroom user folder in one temporary
/// folder, its path canonical.
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temporary folder");
        let root = fs::canonicalize(temp.path()).unwrap();
        let fixture = Self { _temp: temp, root };
        fixture.write("install/sdk/TrenchBroom/GameConfig.cfg", SDK_CONFIG);
        fixture.write("install/sdk/TrenchBroom/postretro.fgd", SDK_FGD);
        fixture.write(
            "install/sdk/TrenchBroom/assets/models/editor/fog_lamp.obj",
            "o lamp\n",
        );
        fixture.manifest("");
        fs::create_dir_all(fixture.root.join("game/content/base")).unwrap();
        fixture
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// The project's manifest: a package with mod `base`, then `extra`.
    fn manifest(&self, extra: &str) {
        self.write(
            "game/postretro.toml",
            &format!("[package]\nname = \"game\"\nmod = \"base\"\n{extra}"),
        );
    }

    fn project(&self) -> PathBuf {
        self.root.join("game")
    }

    fn sdk(&self) -> PathBuf {
        self.root.join("install/sdk/TrenchBroom")
    }

    fn user(&self) -> PathBuf {
        self.root.join("tb")
    }

    fn games(&self, folder: &str) -> PathBuf {
        self.user().join("games").join(folder)
    }

    /// The game path a preference holds: the project's content folder as
    /// TrenchBroom writes a path.
    fn content_path(&self) -> String {
        display_path(&self.project().join("content"))
    }

    fn prefs(&self) -> serde_json::Value {
        serde_json::from_slice(&fs::read(self.user().join("Preferences.json")).unwrap()).unwrap()
    }

    fn marker(&self, folder: &str) -> Marker {
        toml::from_str(&fs::read_to_string(self.games(folder).join(MARKER_FILE)).unwrap()).unwrap()
    }

    fn run(&self, extra: &[&str]) -> Result<Output, String> {
        self.run_with(extra, &self.project(), &SystemLinker, &Quiet, &|_| Ok(()))
    }

    fn run_with(
        &self,
        extra: &[&str],
        working_directory: &Path,
        linker: &dyn Linker,
        detector: &dyn Detector,
        before_step: &dyn Fn(usize) -> Result<(), String>,
    ) -> Result<Output, String> {
        let mut args: Vec<OsString> = vec![
            "--install-root".into(),
            self.root.join("install").into(),
            "--trenchbroom-dir".into(),
            self.user().into(),
        ];
        args.extend(extra.iter().map(OsString::from));
        execute(
            &args,
            working_directory,
            &Seams {
                detector,
                linker,
                before_step,
            },
        )
    }

    fn installed(&self, extra: &[&str]) -> Output {
        let output = self.run(extra).expect("installs");
        assert_eq!(output.code, 0, "{output:?}");
        output
    }

    /// Each of `files`, an entry of the game folder `folder` and its source,
    /// stands as this host allows after the run that printed `output`: a
    /// link, or a copy the report and the marker both list. No other entry
    /// is a copy.
    fn assert_files_follow(&self, folder: &str, output: &Output, files: &[(&str, PathBuf)]) {
        let mut copied = Vec::new();
        for (name, source) in files {
            let entry = self.games(folder).join(name);
            if host_links_files() {
                assert_links_to(&entry, source);
                continue;
            }
            assert!(
                fs::symlink_metadata(&entry).unwrap().is_file(),
                "{} is a copy",
                entry.display()
            );
            assert_eq!(
                fs::read(&entry).unwrap(),
                fs::read(source).unwrap(),
                "{name}"
            );
            copied.push(*name);
        }
        copied.sort();
        assert_eq!(self.marker(folder).copies, copied);
        let listed: Vec<String> = copied
            .iter()
            .map(|name| self.games(folder).join(name).display().to_string())
            .collect();
        assert_eq!(listed_copies(&output.stdout), listed, "{}", output.stdout);
        assert_eq!(
            output.stdout.contains("Copied, not linked"),
            !copied.is_empty(),
            "{}",
            output.stdout
        );
    }
}

/// Whether this host lets the tests make a file link, probed once. Windows
/// refuses one without Developer Mode or elevation, and the install then
/// copies the file.
fn host_links_files() -> bool {
    #[cfg(windows)]
    {
        static ALLOWED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ALLOWED.get_or_init(|| {
            let temp = tempfile::tempdir().expect("temporary folder");
            let target = temp.path().join("target");
            fs::write(&target, "").unwrap();
            std::os::windows::fs::symlink_file(&target, temp.path().join("link")).is_ok()
        })
    }
    #[cfg(not(windows))]
    true
}

/// Every entry under `root`, links recorded by target and never followed.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, String> {
    let mut entries = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let key = path.strip_prefix(root).unwrap().to_path_buf();
        if meta.file_type().is_symlink() {
            entries.insert(
                key,
                format!("link {}", fs::read_link(&path).unwrap().display()),
            );
        } else if meta.is_dir() {
            entries.insert(key, "dir".to_string());
            for entry in fs::read_dir(&path).unwrap() {
                pending.push(entry.unwrap().path());
            }
        } else {
            entries.insert(
                key,
                String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned(),
            );
        }
    }
    entries
}

fn link_target(path: &Path) -> PathBuf {
    assert!(
        fs::symlink_metadata(path).unwrap().file_type().is_symlink(),
        "{} is a link",
        path.display()
    );
    fs::read_link(path).unwrap()
}

/// `entry` is a link to `source`. Windows reads a link back without the
/// verbatim prefix a canonical `source` carries.
fn assert_links_to(entry: &Path, source: &Path) {
    assert_eq!(display_path(&link_target(entry)), display_path(source));
}

fn config(folder: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(folder.join("GameConfig.cfg")).unwrap()).unwrap()
}

/// The step lines a run printed, each continuation line dropped.
fn step_lines(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .take_while(|line| {
            !["Up to date", "Dry run", "Installed", "Stopped"]
                .iter()
                .any(|end| line.starts_with(end))
        })
        .filter(|line| line.starts_with("  ") && !line.starts_with("       "))
        .collect()
}

/// The index of the first step whose line starts with `verb`.
fn step_index(stdout: &str, verb: &str) -> usize {
    step_lines(stdout)
        .iter()
        .position(|line| line.trim_start().starts_with(verb))
        .unwrap_or_else(|| panic!("no `{verb}` step\n{stdout}"))
}

/// A `before_step` that stops the run ahead of step `at`.
fn stop_at(at: usize) -> impl Fn(usize) -> Result<(), String> {
    move |index| {
        if index == at {
            Err("stopped".to_string())
        } else {
            Ok(())
        }
    }
}

/// The paths listed under the report's copies heading, sorted.
fn listed_copies(stdout: &str) -> Vec<String> {
    let mut copies: Vec<String> = stdout
        .lines()
        .skip_while(|line| !line.starts_with("Copied, not linked"))
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .map(|line| line.trim().to_string())
        .collect();
    copies.sort();
    copies
}

const EVERY_KEY: &str = "[trenchbroom]\ngame = \"My Game\"\ndefinitions = [\"tools/my_game.fgd\"]\n\
                         [trenchbroom.face_defaults]\nscale = [2, 2]\noffset = [0, 8]\nrotation = 90\n";

fn with_every_key() -> Fixture {
    let fixture = Fixture::new();
    fixture.manifest(EVERY_KEY);
    fixture.write(
        "game/tools/my_game.fgd",
        "@PointClass base(MapLabel) = my_thing : \"Mine\" []\n",
    );
    fixture
}

#[test]
fn install_with_every_key_writes_config_fgd_links_and_marker() {
    let fixture = with_every_key();
    let output = fixture.installed(&[]);
    let folder = fixture.games("MyGame");

    let mut generated = config(&folder);
    assert_eq!(generated["name"], "My Game");
    assert_eq!(generated["filesystem"]["searchpath"], "base");
    assert_eq!(
        generated["entities"]["definitions"],
        serde_json::json!(["postretro.fgd"])
    );
    assert_eq!(
        generated["faceattribs"]["defaults"],
        serde_json::json!({"offset": [0, 8], "scale": [2, 2], "rotation": 90})
    );
    assert_eq!(generated["version"], 9);
    let mut sdk: serde_json::Value = serde_json::from_str(SDK_CONFIG).unwrap();
    for value in [&mut generated, &mut sdk] {
        value["name"] = serde_json::Value::Null;
        value["filesystem"]["searchpath"] = serde_json::Value::Null;
        value["entities"]["definitions"] = serde_json::Value::Null;
        value["faceattribs"]
            .as_object_mut()
            .unwrap()
            .remove("defaults");
    }
    assert_eq!(generated, sdk, "every other field is the SDK's");

    let fgd = fs::read_to_string(folder.join("postretro.fgd")).unwrap();
    assert!(
        !fs::symlink_metadata(folder.join("postretro.fgd"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let includes: Vec<&str> = fgd
        .lines()
        .filter(|line| line.starts_with("@include"))
        .collect();
    assert_eq!(
        includes,
        ["@include \"postretro-sdk.fgd\"", "@include \"my_game.fgd\""]
    );
    fixture.assert_files_follow(
        "MyGame",
        &output,
        &[
            ("postretro-sdk.fgd", fixture.sdk().join("postretro.fgd")),
            ("my_game.fgd", fixture.project().join("tools/my_game.fgd")),
        ],
    );
    assert_links_to(&folder.join("assets"), &fixture.sdk().join("assets"));

    let marker = fixture.marker("MyGame");
    assert_eq!(marker.project, fixture.project());
    assert_eq!(marker.manifest, fixture.project().join("postretro.toml"));
    assert_eq!(marker.game, "My Game");
    assert_eq!(
        fixture.prefs()["Games/My Game/Path"],
        fixture.content_path()
    );
}

#[test]
fn install_without_definitions_links_the_sdk_fgd() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"Neon\"\n");
    let output = fixture.installed(&[]);
    fixture.assert_files_follow(
        "Neon",
        &output,
        &[("postretro.fgd", fixture.sdk().join("postretro.fgd"))],
    );
    assert!(fs::symlink_metadata(fixture.games("Neon").join("postretro-sdk.fgd")).is_err());
}

#[test]
fn install_without_a_table_installs_postretro() {
    let fixture = Fixture::new();
    fixture.installed(&[]);
    let generated = config(&fixture.games("Postretro"));
    assert_eq!(generated["name"], "Postretro");
    assert!(
        generated["faceattribs"].get("defaults").is_none(),
        "{generated}"
    );
    assert_eq!(fixture.marker("Postretro").game, "Postretro");
}

#[test]
fn game_folder_drops_characters_and_an_empty_or_shipped_name_refuses() {
    for (game, folder) in [("My Game!", "MyGame"), ("Générique", "Gnrique")] {
        let fixture = Fixture::new();
        fixture.manifest(&format!("[trenchbroom]\ngame = \"{game}\"\n"));
        fixture.installed(&[]);
        assert_eq!(config(&fixture.games(folder))["name"], game);
    }
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"!!\"\n");
    let error = fixture.run(&[]).unwrap_err();
    assert!(error.contains("game `!!` leaves no folder name"), "{error}");
    assert!(!fixture.user().exists());
}

#[test]
fn shipped_game_names_and_folders_refuse_even_under_force() {
    for game in ["Half-Life", "Half Life", "quake 2"] {
        let fixture = Fixture::new();
        fixture.manifest(&format!("[trenchbroom]\ngame = \"{game}\"\n"));
        for force in [&[][..], &["--force"][..]] {
            let error = fixture.run(force).unwrap_err();
            assert!(
                error.contains("a game TrenchBroom ships"),
                "{game}: {error}"
            );
            assert!(
                error.contains("`Half-Life`") || error.contains("`Quake 2`"),
                "{error}"
            );
        }
        assert!(!fixture.user().exists());
    }
}

#[test]
fn preferences_keep_other_keys_create_a_missing_file_and_refuse_one_that_does_not_parse() {
    let fixture = Fixture::new();
    fixture.write(
        "tb/Preferences.json",
        "{\"Games/Quake/Path\": \"/quake\", \"Renderer/Brightness\": 1.5, \"Menu/Undo\": [\"Ctrl+Z\"]}",
    );
    fixture.installed(&[]);
    let prefs = fixture.prefs();
    assert_eq!(prefs["Games/Quake/Path"], "/quake");
    assert_eq!(prefs["Renderer/Brightness"], 1.5);
    assert_eq!(prefs["Menu/Undo"], serde_json::json!(["Ctrl+Z"]));
    assert_eq!(prefs["Games/Postretro/Path"], fixture.content_path());

    let fresh = Fixture::new();
    fresh.installed(&[]);
    assert!(fresh.prefs()["Games/Postretro/Path"].is_string());

    let broken = Fixture::new();
    broken.write("tb/Preferences.json", "{ not json");
    let before = snapshot(&broken.user());
    let error = broken.run(&[]).unwrap_err();
    assert!(error.contains("does not parse"), "{error}");
    assert_eq!(snapshot(&broken.user()), before);
}

#[test]
fn second_run_writes_nothing_and_a_face_defaults_change_rewrites_only_the_config() {
    let fixture = with_every_key();
    fixture.installed(&[]);
    let before = snapshot(&fixture.user());
    let again = fixture.installed(&[]);
    assert!(
        again.stdout.contains("Up to date: nothing to write."),
        "{}",
        again.stdout
    );
    assert_eq!(snapshot(&fixture.user()), before);

    fixture.manifest(&EVERY_KEY.replace("scale = [2, 2]", "scale = [4, 4]"));
    let changed = fixture.installed(&[]);
    let after = snapshot(&fixture.user());
    let differing: Vec<&PathBuf> = after
        .iter()
        .filter(|(path, value)| before.get(*path) != Some(value))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(
        differing,
        [&PathBuf::from("games/MyGame/GameConfig.cfg")],
        "{}",
        changed.stdout
    );
}

#[test]
fn dry_run_lists_every_write_and_writes_nothing() {
    let fixture = with_every_key();
    let output = fixture.installed(&["--dry-run"]);
    assert!(!fixture.user().exists(), "{}", output.stdout);
    let folder = fixture.games("MyGame");
    for listed in [
        format!("create {}", folder.display()),
        format!(
            "write  {} (the install marker)",
            folder.join(MARKER_FILE).display()
        ),
        format!("write  {}", folder.join("GameConfig.cfg").display()),
        format!("write  {}", folder.join("postretro.fgd").display()),
        format!("link   {}", folder.join("postretro-sdk.fgd").display()),
        format!("link   {}", folder.join("my_game.fgd").display()),
        format!("link   {}", folder.join("assets").display()),
        "set    Games/My Game/Path".to_string(),
    ] {
        assert!(
            output.stdout.contains(&listed),
            "{listed}\n{}",
            output.stdout
        );
    }
    assert!(
        output.stdout.contains("Dry run: nothing written."),
        "{}",
        output.stdout
    );

    // Against an installed folder, the listing names only what changes.
    fixture.installed(&[]);
    fixture.manifest(&EVERY_KEY.replace("rotation = 90", "rotation = 45"));
    let before = snapshot(&fixture.user());
    let output = fixture.installed(&["--dry-run"]);
    assert_eq!(snapshot(&fixture.user()), before);
    let steps: Vec<&str> = output
        .stdout
        .lines()
        .filter(|line| line.starts_with("  "))
        .collect();
    let mut expected = vec![format!(
        "  write  {}",
        folder.join("GameConfig.cfg").display()
    )];
    if !host_links_files() {
        // The copies the run would keep are listed after the steps.
        for name in ["postretro-sdk.fgd", "my_game.fgd"] {
            expected.push(format!("  {}", folder.join(name).display()));
        }
    }
    assert_eq!(steps, expected);
}

/// Another project's install in the folder: its manifest still exists.
fn foreign_install(fixture: &Fixture) -> PathBuf {
    let other = fixture.root.join("other");
    fixture.write(
        "other/postretro.toml",
        "[package]\nname = \"other\"\nmod = \"base\"\n",
    );
    fs::create_dir_all(other.join("content/base")).unwrap();
    fixture
        .run_with(
            &["--project", "../other"],
            &fixture.project(),
            &SystemLinker,
            &Quiet,
            &|_| Ok(()),
        )
        .expect("the other project installs");
    other
}

#[test]
fn foreign_marker_refuses_naming_both_and_force_takes_the_folder() {
    let fixture = Fixture::new();
    let other = foreign_install(&fixture);
    let before = snapshot(&fixture.user());
    let error = fixture.run(&[]).unwrap_err();
    assert!(
        error.contains(&other.join("postretro.toml").display().to_string()),
        "{error}"
    );
    assert!(
        error.contains(
            &fixture
                .project()
                .join("postretro.toml")
                .display()
                .to_string()
        ),
        "{error}"
    );
    assert!(
        error.contains("`[trenchbroom] game`") && error.contains("--force"),
        "{error}"
    );
    assert_eq!(snapshot(&fixture.user()), before);

    fixture.installed(&["--force"]);
    assert_eq!(
        fixture.marker("Postretro").manifest,
        fixture.project().join("postretro.toml")
    );
}

#[test]
fn another_folder_declaring_the_name_refuses_even_under_force() {
    let fixture = Fixture::new();
    fixture.write("tb/games/postretro-old/GameConfig.cfg", SDK_CONFIG);
    let before = snapshot(&fixture.user());
    for force in [&[][..], &["--force"][..]] {
        let error = fixture.run(force).unwrap_err();
        assert!(
            error.contains(&fixture.games("postretro-old").display().to_string()),
            "{error}"
        );
        assert!(
            error.contains("also declares the TrenchBroom game `Postretro`"),
            "{error}"
        );
        assert_eq!(snapshot(&fixture.user()), before);
    }
}

#[test]
fn marker_of_a_moved_project_is_adopted_with_a_note() {
    let fixture = Fixture::new();
    let other = foreign_install(&fixture);
    fs::remove_dir_all(&other).unwrap();
    let output = fixture.installed(&[]);
    assert!(
        output.stdout.contains("no longer exists"),
        "{}",
        output.stdout
    );
    assert_eq!(
        fixture.marker("Postretro").manifest,
        fixture.project().join("postretro.toml")
    );
}

#[test]
fn marker_of_another_manifest_in_the_same_folder_refuses() {
    let fixture = Fixture::new();
    fixture.write(
        "game/other.toml",
        "[package]\nname = \"other\"\nmod = \"base\"\n",
    );
    fixture.installed(&["--manifest", "other.toml"]);
    let error = fixture.run(&[]).unwrap_err();
    assert!(error.contains("another project"), "{error}");
    assert!(
        error.contains(&fixture.project().join("other.toml").display().to_string()),
        "{error}"
    );
}

#[test]
fn renamed_back_to_a_folder_holding_profiles_refuses_and_force_keeps_them() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"A\"\n");
    fixture.installed(&[]);
    fixture.write("tb/games/A/CompilationProfiles.cfg", PROFILE);
    fixture.write("tb/games/A/GameEngineProfiles.cfg", PROFILE);
    fixture.manifest("[trenchbroom]\ngame = \"B\"\n");
    fixture.installed(&[]);
    fixture.manifest("[trenchbroom]\ngame = \"A\"\n");
    let error = fixture.run(&[]).unwrap_err();
    assert!(error.contains("--force"), "{error}");
    fixture.installed(&["--force"]);
    for profile in ["CompilationProfiles.cfg", "GameEngineProfiles.cfg"] {
        assert_eq!(
            fs::read_to_string(fixture.games("A").join(profile)).unwrap(),
            PROFILE
        );
    }
    assert_eq!(config(&fixture.games("A"))["name"], "A");
}

#[test]
fn manual_install_refuses_and_force_keeps_its_profiles() {
    let fixture = Fixture::new();
    fixture.write("tb/games/Postretro/GameConfig.cfg", "{\"version\": 9}");
    fixture.write("tb/games/Postretro/CompilationProfiles.cfg", PROFILE);
    fixture.write("tb/games/Postretro/GameEngineProfiles.cfg", PROFILE);
    let error = fixture.run(&[]).unwrap_err();
    assert!(
        error.contains("no install marker") && error.contains("--force"),
        "{error}"
    );
    let output = fixture.installed(&["--force"]);
    let folder = fixture.games("Postretro");
    for profile in ["CompilationProfiles.cfg", "GameEngineProfiles.cfg"] {
        assert_eq!(fs::read_to_string(folder.join(profile)).unwrap(), PROFILE);
    }
    assert_eq!(config(&folder)["name"], "Postretro");
    fixture.assert_files_follow(
        "Postretro",
        &output,
        &[("postretro.fgd", fixture.sdk().join("postretro.fgd"))],
    );
}

#[cfg(unix)]
#[test]
fn linked_game_folder_refuses_and_force_makes_a_real_folder_with_profile_copies() {
    let fixture = Fixture::new();
    // The hand install the old docs allowed: the game folder links to the SDK.
    fixture.write("install/sdk/TrenchBroom/CompilationProfiles.cfg", PROFILE);
    fixture.write("install/sdk/TrenchBroom/GameEngineProfiles.cfg", PROFILE);
    fs::create_dir_all(fixture.user().join("games")).unwrap();
    std::os::unix::fs::symlink(fixture.sdk(), fixture.games("Postretro")).unwrap();
    let sdk_before = snapshot(&fixture.root.join("install"));

    let error = fixture.run(&[]).unwrap_err();
    assert!(
        error.contains("is a link") && error.contains("--force"),
        "{error}"
    );
    fixture.installed(&["--force"]);

    let folder = fixture.games("Postretro");
    assert!(fs::symlink_metadata(&folder).unwrap().is_dir());
    for profile in ["CompilationProfiles.cfg", "GameEngineProfiles.cfg"] {
        assert!(
            fs::symlink_metadata(folder.join(profile))
                .unwrap()
                .is_file()
        );
        assert_eq!(fs::read_to_string(folder.join(profile)).unwrap(), PROFILE);
    }
    assert_eq!(config(&folder)["name"], "Postretro");
    assert_eq!(snapshot(&fixture.root.join("install")), sdk_before);
}

// Regression (research P1): the owner's machine links `GameConfig.cfg` and
// `postretro.fgd` into the SDK; writing through them would rewrite the SDK.
#[cfg(unix)]
#[test]
fn linked_entries_into_the_sdk_are_replaced_not_written_through() {
    let fixture = Fixture::new();
    let folder = fixture.games("Postretro");
    fs::create_dir_all(&folder).unwrap();
    for name in ["GameConfig.cfg", "postretro.fgd"] {
        std::os::unix::fs::symlink(fixture.sdk().join(name), folder.join(name)).unwrap();
    }
    fixture.manifest("[trenchbroom]\ndefinitions = [\"my.fgd\"]\n");
    fixture.write("game/my.fgd", "// mine\n");
    let sdk_before = snapshot(&fixture.root.join("install"));
    fixture.installed(&["--force"]);
    assert_eq!(snapshot(&fixture.root.join("install")), sdk_before);
    assert!(
        fs::symlink_metadata(folder.join("GameConfig.cfg"))
            .unwrap()
            .is_file()
    );
    assert!(
        fs::symlink_metadata(folder.join("postretro.fgd"))
            .unwrap()
            .is_file()
    );
    assert_eq!(
        link_target(&folder.join("postretro-sdk.fgd")),
        fixture.sdk().join("postretro.fgd")
    );
}

#[test]
fn rename_moves_the_install_and_the_game_path() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"A\"\n");
    fixture.installed(&[]);
    fixture.write("tb/games/A/CompilationProfiles.cfg", PROFILE);
    fixture.manifest("[trenchbroom]\ngame = \"B\"\n");
    fixture.installed(&[]);

    assert_eq!(config(&fixture.games("B"))["name"], "B");
    let left: Vec<PathBuf> = snapshot(&fixture.games("A")).into_keys().collect();
    assert_eq!(
        left,
        [PathBuf::new(), PathBuf::from("CompilationProfiles.cfg")]
    );
    let prefs = fixture.prefs();
    assert!(prefs.get("Games/A/Path").is_none(), "{prefs}");
    assert!(prefs["Games/B/Path"].is_string(), "{prefs}");
}

// A former folder's config, hand-edited to a shipped game's name, never
// costs that game its path.
#[test]
fn rename_keeps_the_key_of_a_shipped_game_a_former_config_names() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"A\"\n");
    fixture.installed(&[]);
    fixture.write("tb/games/A/GameConfig.cfg", "{\"name\": \"Quake\"}");
    let mut prefs = fixture.prefs();
    prefs["Games/Quake/Path"] = serde_json::json!("/games/quake");
    fixture.write("tb/Preferences.json", &prefs.to_string());
    fixture.manifest("[trenchbroom]\ngame = \"B\"\n");
    fixture.installed(&[]);

    let prefs = fixture.prefs();
    assert_eq!(prefs["Games/Quake/Path"], "/games/quake", "{prefs}");
    assert!(prefs.get("Games/A/Path").is_none(), "{prefs}");
    assert!(prefs["Games/B/Path"].is_string(), "{prefs}");
}

// Research P9: every refusal for B runs before A or the preferences change.
#[test]
fn rename_into_a_refusing_folder_touches_nothing_and_dry_run_lists_the_removals() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"A\"\n");
    fixture.installed(&[]);
    fixture.write("tb/games/B/GameConfig.cfg", "{\"name\": \"Hand\"}");
    fixture.manifest("[trenchbroom]\ngame = \"B\"\n");
    let before = snapshot(&fixture.user());
    let error = fixture.run(&[]).unwrap_err();
    assert!(error.contains("no install marker"), "{error}");
    assert_eq!(snapshot(&fixture.user()), before);

    fixture.manifest("[trenchbroom]\ngame = \"C\"\n");
    let output = fixture.installed(&["--dry-run"]);
    for listed in [
        format!(
            "remove {}",
            fixture.games("A").join("GameConfig.cfg").display()
        ),
        format!("remove {}", fixture.games("A").join(MARKER_FILE).display()),
        "and remove Games/A/Path".to_string(),
    ] {
        assert!(
            output.stdout.contains(&listed),
            "{listed}\n{}",
            output.stdout
        );
    }
    assert_eq!(snapshot(&fixture.user()), before);
}

// Research P10: one folder, two names.
#[test]
fn rename_within_one_folder_moves_the_game_path() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"My Game\"\n");
    fixture.installed(&[]);
    fixture.manifest("[trenchbroom]\ngame = \"MyGame\"\n");
    fixture.installed(&[]);
    assert_eq!(config(&fixture.games("MyGame"))["name"], "MyGame");
    assert_eq!(fixture.marker("MyGame").game, "MyGame");
    let prefs = fixture.prefs();
    assert!(prefs.get("Games/My Game/Path").is_none(), "{prefs}");
    assert!(prefs["Games/MyGame/Path"].is_string(), "{prefs}");
    let again = fixture.installed(&[]);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
}

// Research P11: a former folder's links go as links.
#[test]
fn rename_removes_links_as_links() {
    let fixture = with_every_key();
    fixture.installed(&[]);
    let sdk_before = snapshot(&fixture.root.join("install"));
    let project_before = snapshot(&fixture.project().join("tools"));
    fixture.manifest(&EVERY_KEY.replace("My Game", "Other"));
    fixture.installed(&[]);
    assert_eq!(snapshot(&fixture.root.join("install")), sdk_before);
    assert_eq!(snapshot(&fixture.project().join("tools")), project_before);
    assert_eq!(
        snapshot(&fixture.games("MyGame")).len(),
        1,
        "only the folder itself is left"
    );
}

#[cfg(unix)]
#[test]
fn one_project_by_three_paths_is_one_project() {
    let fixture = Fixture::new();
    fixture.installed(&[]);
    fs::create_dir_all(fixture.root.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(fixture.project(), fixture.root.join("linked")).unwrap();
    let by_dots = fixture.run_with(
        &["--project", "../game/content/../"],
        &fixture.root.join("elsewhere"),
        &SystemLinker,
        &Quiet,
        &|_| Ok(()),
    );
    assert_eq!(by_dots.expect("by `..`").code, 0);
    let by_link = fixture.run_with(
        &[],
        &fixture.root.join("linked/content"),
        &SystemLinker,
        &Quiet,
        &|_| Ok(()),
    );
    assert!(
        by_link
            .expect("through a link")
            .stdout
            .contains("Up to date")
    );
    assert_eq!(fixture.marker("Postretro").project, fixture.project());
    assert_eq!(
        fixture.prefs()["Games/Postretro/Path"],
        fixture.project().join("content").display().to_string()
    );
}

// Research P3: the marker first, the preference after every entry.
#[test]
fn stopped_run_completes_without_force_and_leaves_preferences_alone() {
    let fixture = with_every_key();
    fixture.write("tb/Preferences.json", "{\"Games/Quake/Path\": \"/quake\"}");
    let prefs_before = fs::read(fixture.user().join("Preferences.json")).unwrap();
    let stopped = fixture
        .run_with(&[], &fixture.project(), &SystemLinker, &Quiet, &stop_at(2))
        .expect("reports the stop");
    assert_eq!(stopped.code, 1, "{stopped:?}");
    assert!(
        stopped.stdout.contains("Stopped partway: 2 of "),
        "{}",
        stopped.stdout
    );
    assert!(stopped.stderr.contains("stopped"), "{}", stopped.stderr);
    assert!(
        stopped.stderr.contains("again to finish"),
        "{}",
        stopped.stderr
    );
    assert!(fixture.games("MyGame").join(MARKER_FILE).is_file());
    assert_eq!(
        fs::read(fixture.user().join("Preferences.json")).unwrap(),
        prefs_before
    );

    let output = fixture.installed(&[]);
    assert!(output.stdout.contains("Installed"), "{}", output.stdout);
    let again = fixture.installed(&[]);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);

    // A stop just before the preference: every entry written, the file as it was.
    let fresh = with_every_key();
    fresh.write("tb/Preferences.json", "{\"Games/Quake/Path\": \"/quake\"}");
    let at = step_index(&fresh.installed(&["--dry-run"]).stdout, "set ");
    let stopped = fresh
        .run_with(&[], &fresh.project(), &SystemLinker, &Quiet, &stop_at(at))
        .expect("reports the stop");
    assert_eq!(stopped.code, 1, "{stopped:?}");
    assert_eq!(
        fs::read(fresh.user().join("Preferences.json")).unwrap(),
        prefs_before
    );
    let output = fresh.installed(&[]);
    assert!(output.stdout.contains("Installed"), "{}", output.stdout);
    let again = fresh.installed(&[]);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
}

// A run stopped at the preference has settled its marker first, so the
// copies it made are recorded, and its report lists them.
#[test]
fn run_stopped_at_the_preference_records_and_lists_its_copies() {
    let fixture = with_every_key();
    let at = step_index(&fixture.installed(&["--dry-run"]).stdout, "set ");
    let stopped = fixture
        .run_with(&[], &fixture.project(), &NoLinks, &Quiet, &stop_at(at))
        .expect("reports the stop");
    assert_eq!(stopped.code, 1, "{stopped:?}");
    assert!(
        stopped
            .stdout
            .contains(&format!("Stopped partway: {at} of ")),
        "{}",
        stopped.stdout
    );
    let folder = fixture.games("MyGame");
    let mut expected: Vec<String> = ["postretro-sdk.fgd", "my_game.fgd", "assets"]
        .iter()
        .map(|name| folder.join(name).display().to_string())
        .collect();
    expected.sort();
    assert_eq!(
        listed_copies(&stopped.stdout),
        expected,
        "{}",
        stopped.stdout
    );
    assert_eq!(
        fixture.marker("MyGame").copies,
        ["assets", "my_game.fgd", "postretro-sdk.fgd"]
    );

    let resumed = run_without_links(&fixture);
    assert!(resumed.stdout.contains("Installed"), "{}", resumed.stdout);
    assert!(
        step_lines(&resumed.stdout)
            .iter()
            .all(|line| !line.contains("link ")),
        "the recorded copies are kept, not linked again\n{}",
        resumed.stdout
    );
    let again = run_without_links(&fixture);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
}

// Research P10: a rename within one folder stopped before the preference.
// The marker still records the former name, so the next run removes its key.
#[test]
fn rename_within_one_folder_stopped_at_the_preference_finishes_next_run() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"My Game\"\n");
    fixture.installed(&[]);
    fixture.manifest("[trenchbroom]\ngame = \"MyGame\"\n");
    let at = step_index(&fixture.installed(&["--dry-run"]).stdout, "set ");
    let stopped = fixture
        .run_with(&[], &fixture.project(), &SystemLinker, &Quiet, &stop_at(at))
        .expect("reports the stop");
    assert_eq!(stopped.code, 1, "{stopped:?}");
    assert_eq!(fixture.marker("MyGame").game, "My Game");
    assert!(fixture.prefs()["Games/My Game/Path"].is_string());

    let output = fixture.installed(&[]);
    assert!(output.stdout.contains("Installed"), "{}", output.stdout);
    let prefs = fixture.prefs();
    assert!(prefs.get("Games/My Game/Path").is_none(), "{prefs}");
    assert!(prefs["Games/MyGame/Path"].is_string(), "{prefs}");
    assert_eq!(fixture.marker("MyGame").game, "MyGame");
    let again = fixture.installed(&[]);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
}

// Research P9 and P10: a rename across folders stopped before the
// preference keeps the former folder's marker, so the next run finds it.
#[test]
fn rename_across_folders_stopped_at_the_preference_finishes_next_run() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"A\"\n");
    fixture.installed(&[]);
    fixture.manifest("[trenchbroom]\ngame = \"B\"\n");
    let at = step_index(&fixture.installed(&["--dry-run"]).stdout, "set ");
    let stopped = fixture
        .run_with(&[], &fixture.project(), &SystemLinker, &Quiet, &stop_at(at))
        .expect("reports the stop");
    assert_eq!(stopped.code, 1, "{stopped:?}");
    assert_eq!(fixture.marker("A").game, "A");
    assert!(fixture.prefs()["Games/A/Path"].is_string());

    let output = fixture.installed(&[]);
    assert!(output.stdout.contains("Installed"), "{}", output.stdout);
    let prefs = fixture.prefs();
    assert!(prefs.get("Games/A/Path").is_none(), "{prefs}");
    assert!(prefs["Games/B/Path"].is_string(), "{prefs}");
    let left: Vec<PathBuf> = snapshot(&fixture.games("A")).into_keys().collect();
    assert_eq!(left, [PathBuf::new()], "folder A keeps none of the install");
    assert_eq!(fixture.marker("B").game, "B");
    let again = fixture.installed(&[]);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
}

// A rename across folders stopped partway through the former folder's
// removals: its marker goes last, so the next run finds it and finishes.
#[test]
fn rename_stopped_partway_through_the_former_folder_finishes_its_cleanup_next_run() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"A\"\n");
    fixture.installed(&[]);
    fixture.manifest("[trenchbroom]\ngame = \"B\"\n");
    let dry_run = fixture.installed(&["--dry-run"]).stdout;
    let first_removal = step_index(&dry_run, "remove ");
    assert!(
        step_lines(&dry_run)[first_removal].contains(&fixture.games("A").display().to_string()),
        "{dry_run}"
    );
    let stopped = fixture
        .run_with(
            &[],
            &fixture.project(),
            &SystemLinker,
            &Quiet,
            &stop_at(first_removal + 1),
        )
        .expect("reports the stop");
    assert_eq!(stopped.code, 1, "{stopped:?}");
    assert!(fixture.games("A").join(MARKER_FILE).is_file());
    assert!(snapshot(&fixture.games("A")).len() > 2, "removals remain");

    let output = fixture.installed(&[]);
    assert!(output.stdout.contains("Installed"), "{}", output.stdout);
    let left: Vec<PathBuf> = snapshot(&fixture.games("A")).into_keys().collect();
    assert_eq!(left, [PathBuf::new()], "{}", output.stdout);
    let prefs = fixture.prefs();
    assert!(prefs.get("Games/A/Path").is_none(), "{prefs}");
    assert!(prefs["Games/B/Path"].is_string(), "{prefs}");
    let again = fixture.installed(&[]);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
}

// A rename stopped after the preference but before the marker's last write
// leaves a config declaring a name its marker does not record. A further
// rename, away or back, removes that name's key as well.
#[test]
fn rename_after_a_rename_stopped_before_its_last_marker_removes_every_former_key() {
    for last in ["Other", "My Game"] {
        let fixture = Fixture::new();
        fixture.manifest("[trenchbroom]\ngame = \"My Game\"\n");
        fixture.installed(&[]);
        fixture.manifest("[trenchbroom]\ngame = \"MyGame\"\n");
        let dry_run = fixture.installed(&["--dry-run"]).stdout;
        let at = step_index(&dry_run, "set ") + 1;
        assert!(
            step_lines(&dry_run)[at].ends_with("(the install marker)"),
            "{dry_run}"
        );
        let stopped = fixture
            .run_with(&[], &fixture.project(), &SystemLinker, &Quiet, &stop_at(at))
            .expect("reports the stop");
        assert_eq!(stopped.code, 1, "{stopped:?}");
        assert_eq!(fixture.marker("MyGame").game, "My Game");
        assert_eq!(config(&fixture.games("MyGame"))["name"], "MyGame");
        assert!(fixture.prefs()["Games/MyGame/Path"].is_string());

        fixture.manifest(&format!("[trenchbroom]\ngame = \"{last}\"\n"));
        fixture.installed(&[]);
        let prefs = fixture.prefs();
        for name in ["My Game", "MyGame", "Other"] {
            let key = format!("Games/{name}/Path");
            if name == last {
                assert!(prefs[key.as_str()].is_string(), "{last}: {prefs}");
            } else {
                assert!(prefs.get(&key).is_none(), "{last}: {key}: {prefs}");
            }
        }
        let again = fixture.installed(&[]);
        assert!(
            again.stdout.contains("Up to date"),
            "{last}: {}",
            again.stdout
        );
    }
}

// Research P4: every refusal check runs before the plan prints.
#[test]
fn dry_run_refuses_as_the_run_would() {
    let fixture = Fixture::new();
    foreign_install(&fixture);
    let before = snapshot(&fixture.user());
    let error = fixture.run(&["--dry-run"]).unwrap_err();
    assert!(error.contains("another project"), "{error}");
    assert_eq!(snapshot(&fixture.user()), before);
}

// Research P5.
#[test]
fn relative_trenchbroom_dir_installs_under_the_working_directory() {
    let fixture = Fixture::new();
    let output = execute(
        &[
            "--install-root".into(),
            "../install".into(),
            "--trenchbroom-dir".into(),
            "../tb-relative".into(),
        ],
        &fixture.project(),
        &Seams {
            detector: &Quiet,
            linker: &SystemLinker,
            before_step: &|_| Ok(()),
        },
    )
    .expect("installs");
    assert_eq!(output.code, 0);
    let folder = fixture.root.join("tb-relative/games/Postretro");
    let marker: Marker =
        toml::from_str(&fs::read_to_string(folder.join(MARKER_FILE)).unwrap()).unwrap();
    assert!(marker.project.is_absolute() && marker.manifest.is_absolute());
    assert!(link_target(&folder.join("assets")).is_absolute());
    let prefs: serde_json::Value = serde_json::from_slice(
        &fs::read(fixture.root.join("tb-relative/Preferences.json")).unwrap(),
    )
    .unwrap();
    assert!(Path::new(prefs["Games/Postretro/Path"].as_str().unwrap()).is_absolute());
}

// Research P6: containment is judged on the entry as written.
#[cfg(unix)]
#[test]
fn definition_linking_outside_the_project_installs() {
    let fixture = Fixture::new();
    fixture.write("shared/common.fgd", "// shared\n");
    fs::create_dir_all(fixture.project().join("tools")).unwrap();
    std::os::unix::fs::symlink(
        fixture.root.join("shared/common.fgd"),
        fixture.project().join("tools/common.fgd"),
    )
    .unwrap();
    fixture.manifest("[trenchbroom]\ndefinitions = [\"tools/common.fgd\"]\n");
    fixture.installed(&[]);
    assert_eq!(
        link_target(&fixture.games("Postretro").join("common.fgd")),
        fixture.project().join("tools/common.fgd")
    );
}

#[test]
fn reserved_duplicate_or_missing_definitions_refuse_naming_the_entry() {
    for (definitions, files, named) in [
        (
            "[\"tools/postretro.fgd\"]",
            &["tools/postretro.fgd"][..],
            "`tools/postretro.fgd`",
        ),
        (
            "[\"postretro-sdk.fgd\"]",
            &["postretro-sdk.fgd"][..],
            "`postretro-sdk.fgd`",
        ),
        (
            "[\"a/x.fgd\", \"b/x.fgd\"]",
            &["a/x.fgd", "b/x.fgd"][..],
            "`b/x.fgd`",
        ),
        ("[\"tools/missing.fgd\"]", &[][..], "`tools/missing.fgd`"),
        (
            "[\"tools/assets\"]",
            &["tools/assets"][..],
            "`tools/assets` under `[trenchbroom] definitions` is named `assets`, a name the \
             install keeps",
        ),
        (
            "[\"tools/Postretro.FGD\"]",
            &["tools/Postretro.FGD"][..],
            "a name the install keeps",
        ),
        (
            "[\"a/x.fgd\", \"a/x.fgd\"]",
            &["a/x.fgd"][..],
            "`a/x.fgd` under `[trenchbroom] definitions` is listed twice",
        ),
        // `ſ` folds to `s` on APFS and NTFS, so each names a kept entry there.
        (
            "[\"tools/CompilationProfile\u{17f}.cfg\"]",
            &["tools/CompilationProfile\u{17f}.cfg"][..],
            "a name the install keeps",
        ),
        (
            "[\"tools/po\u{17f}tretro.fgd\"]",
            &["tools/po\u{17f}tretro.fgd"][..],
            "a name the install keeps",
        ),
        // Never written: Windows could not hold the file the row needs.
        (
            "[\"tools/aux.fgd\"]",
            &[][..],
            "device name Windows reserves",
        ),
    ] {
        let fixture = Fixture::new();
        fixture.manifest(&format!("[trenchbroom]\ndefinitions = {definitions}\n"));
        for file in files {
            fixture.write(&format!("game/{file}"), "// fgd\n");
        }
        let error = fixture.run(&[]).unwrap_err();
        assert!(error.contains(named), "{definitions}: {error}");
        assert!(!fixture.user().exists(), "{definitions}");
    }
}

// A `games` the install cannot list is no empty one: it refuses, as
// `--dry-run` does, and writes nothing.
#[test]
fn games_that_is_a_file_refuses_and_dry_run_refuses_alike() {
    let fixture = Fixture::new();
    fixture.write("tb/games", "not a folder\n");
    let before = snapshot(&fixture.user());
    let error = fixture.run(&[]).unwrap_err();
    assert!(
        error.contains(&fixture.user().join("games").display().to_string()),
        "{error}"
    );
    assert!(error.contains("--trenchbroom-dir"), "{error}");
    assert_eq!(fixture.run(&["--dry-run"]).unwrap_err(), error);
    assert_eq!(snapshot(&fixture.user()), before);
}

#[test]
fn folder_holding_only_os_litter_or_an_install_scratch_file_installs_without_force() {
    for name in [".DS_Store", ".GameConfig.cfg.postretro-412.tmp"] {
        let fixture = Fixture::new();
        fixture.write(&format!("tb/games/Postretro/{name}"), "litter");
        fixture.installed(&[]);
        assert_eq!(fixture.marker("Postretro").game, "Postretro", "{name}");
        assert!(
            fixture.games("Postretro").join(name).is_file(),
            "{name} is not the install's to remove"
        );
    }
}

/// The words every refusal of a link source the install would remove holds.
#[cfg(unix)]
fn refuses_a_doomed_source(error: &str, source: &Path) {
    for says in [
        format!("{}, a source the install links to,", source.display()),
        "the install would remove or replace it".to_string(),
        "--force does not override this".to_string(),
    ] {
        assert!(error.contains(&says), "{says}\n{error}");
    }
}

// A source the install would remove or replace, then link to, refuses even
// under --force: the SDK's game moved into the game folder and linked back,
// a project FGD linking to an entry of the game folder, or to an entry of a
// former folder the rename clears.
#[cfg(unix)]
#[test]
fn link_sources_the_install_would_remove_refuse_even_under_force() {
    let moved = Fixture::new();
    fs::create_dir_all(moved.user().join("games")).unwrap();
    fs::rename(moved.sdk(), moved.games("Postretro")).unwrap();
    std::os::unix::fs::symlink(moved.games("Postretro"), moved.sdk()).unwrap();
    let before = snapshot(&moved.user());
    let error = moved.run(&["--force"]).unwrap_err();
    refuses_a_doomed_source(&error, &moved.games("Postretro").join("postretro.fgd"));
    assert_eq!(snapshot(&moved.user()), before);

    let linked = Fixture::new();
    linked.write("tb/games/Postretro/my.fgd", "// the only copy\n");
    fs::create_dir_all(linked.project().join("tools")).unwrap();
    std::os::unix::fs::symlink(
        linked.games("Postretro").join("my.fgd"),
        linked.project().join("tools/my.fgd"),
    )
    .unwrap();
    linked.manifest("[trenchbroom]\ndefinitions = [\"tools/my.fgd\"]\n");
    let before = snapshot(&linked.user());
    let error = linked.run(&["--force"]).unwrap_err();
    refuses_a_doomed_source(&error, &linked.games("Postretro").join("my.fgd"));
    assert_eq!(snapshot(&linked.user()), before);

    // Only folder A's copy of the FGD is left, and the project links to it;
    // renaming to B would remove A's entries.
    let former = Fixture::new();
    former.manifest("[trenchbroom]\ngame = \"A\"\ndefinitions = [\"tools/my.fgd\"]\n");
    former.write("game/tools/my.fgd", "// mine\n");
    run_without_links(&former);
    fs::remove_file(former.project().join("tools/my.fgd")).unwrap();
    std::os::unix::fs::symlink(
        former.games("A").join("my.fgd"),
        former.project().join("tools/my.fgd"),
    )
    .unwrap();
    former.manifest("[trenchbroom]\ngame = \"B\"\ndefinitions = [\"tools/my.fgd\"]\n");
    let before = snapshot(&former.user());
    let error = former.run(&["--force"]).unwrap_err();
    refuses_a_doomed_source(&error, &former.games("A").join("my.fgd"));
    assert_eq!(snapshot(&former.user()), before);
}

// A source in a game folder, but not one of the install's entries, stays,
// so the install links to it.
#[cfg(unix)]
#[test]
fn link_source_beside_the_install_in_its_game_folder_installs() {
    let fixture = Fixture::new();
    fixture.installed(&[]);
    fixture.write("tb/games/Postretro/mine/my.fgd", "// beside the install\n");
    fs::create_dir_all(fixture.project().join("tools")).unwrap();
    std::os::unix::fs::symlink(
        fixture.games("Postretro").join("mine/my.fgd"),
        fixture.project().join("tools/my.fgd"),
    )
    .unwrap();
    fixture.manifest("[trenchbroom]\ndefinitions = [\"tools/my.fgd\"]\n");
    fixture.installed(&[]);
    let folder = fixture.games("Postretro");
    assert_eq!(
        link_target(&folder.join("my.fgd")),
        fixture.project().join("tools/my.fgd")
    );
    assert_eq!(
        fs::read_to_string(folder.join("mine/my.fgd")).unwrap(),
        "// beside the install\n"
    );
}

// A project path TOML cannot record refuses before the first write, not
// after the folder is made.
#[cfg(target_os = "linux")]
#[test]
fn project_path_the_marker_cannot_record_refuses_before_any_write() {
    use std::os::unix::ffi::OsStrExt;

    let fixture = Fixture::new();
    let project = fixture.root.join(std::ffi::OsStr::from_bytes(b"g\xffame"));
    fs::create_dir_all(project.join("content/base")).unwrap();
    fs::write(
        project.join("postretro.toml"),
        "[package]\nname = \"game\"\nmod = \"base\"\n",
    )
    .unwrap();
    let error = fixture
        .run_with(&[], &project, &SystemLinker, &Quiet, &|_| Ok(()))
        .unwrap_err();
    assert!(error.contains("valid UTF-8"), "{error}");
    assert!(!fixture.user().exists());
}

#[test]
fn install_root_without_the_sdk_config_refuses_and_writes_nothing() {
    let fixture = Fixture::new();
    fs::remove_file(fixture.sdk().join("GameConfig.cfg")).unwrap();
    let error = fixture.run(&[]).unwrap_err();
    assert!(
        error.contains(&fixture.sdk().join("GameConfig.cfg").display().to_string()),
        "{error}"
    );
    assert!(error.contains("--install-root"), "{error}");
    assert!(!fixture.user().exists());
}

/// A run whose every link is refused, as Windows without symlink rights
/// refuses them.
fn run_without_links(fixture: &Fixture) -> Output {
    let output = fixture
        .run_with(&[], &fixture.project(), &NoLinks, &Quiet, &|_| Ok(()))
        .expect("installs");
    assert_eq!(output.code, 0, "{output:?}");
    output
}

#[test]
fn failed_links_copy_and_the_report_lists_the_copies() {
    let fixture = with_every_key();
    let output = run_without_links(&fixture);
    let folder = fixture.games("MyGame");
    let mut expected = Vec::new();
    for name in ["postretro-sdk.fgd", "my_game.fgd", "assets"] {
        let entry = folder.join(name);
        assert!(
            !fs::symlink_metadata(&entry)
                .unwrap()
                .file_type()
                .is_symlink(),
            "{name}"
        );
        expected.push(entry.display().to_string());
    }
    expected.sort();
    assert_eq!(listed_copies(&output.stdout), expected, "{}", output.stdout);
    assert!(
        output
            .stdout
            .contains("run the install again after the source changes"),
        "{}",
        output.stdout
    );
    assert_eq!(
        fs::read_to_string(folder.join("assets/models/editor/fog_lamp.obj")).unwrap(),
        "o lamp\n"
    );
    assert_eq!(
        fixture.marker("MyGame").copies,
        ["assets", "my_game.fgd", "postretro-sdk.fgd"]
    );

    // Where links stay refused, a second run with current copies writes
    // nothing, and still lists the copies it keeps.
    let before = snapshot(&fixture.user());
    let again = run_without_links(&fixture);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
    assert_eq!(listed_copies(&again.stdout), expected, "{}", again.stdout);
    assert_eq!(snapshot(&fixture.user()), before);
}

// The marker records copies in one order whichever run copied them, so a
// run after a re-copy changes nothing.
#[test]
fn a_recopied_source_leaves_the_next_run_up_to_date() {
    let fixture = with_every_key();
    run_without_links(&fixture);
    fixture.write(
        "install/sdk/TrenchBroom/postretro.fgd",
        "// newer classes\n",
    );
    run_without_links(&fixture);
    assert_eq!(
        fs::read_to_string(fixture.games("MyGame").join("postretro-sdk.fgd")).unwrap(),
        "// newer classes\n"
    );
    let before = snapshot(&fixture.user());
    let again = run_without_links(&fixture);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
    assert!(step_lines(&again.stdout).is_empty(), "{}", again.stdout);
    assert_eq!(snapshot(&fixture.user()), before);
}

#[test]
fn dropped_definitions_go_and_the_marker_records_what_stays() {
    let fixture = with_every_key();
    run_without_links(&fixture);
    let project_before = snapshot(&fixture.project().join("tools"));
    fixture.manifest(&EVERY_KEY.replace("definitions = [\"tools/my_game.fgd\"]\n", ""));
    let output = run_without_links(&fixture);
    let folder = fixture.games("MyGame");
    for gone in ["my_game.fgd", "postretro-sdk.fgd"] {
        assert!(
            fs::symlink_metadata(folder.join(gone)).is_err(),
            "{gone}\n{}",
            output.stdout
        );
    }
    assert_eq!(
        fs::read_to_string(folder.join("postretro.fgd")).unwrap(),
        SDK_FGD,
        "a copy of the SDK's FGD"
    );
    let marker = fixture.marker("MyGame");
    assert_eq!(
        marker.entries,
        ["GameConfig.cfg", "postretro.fgd", "assets"]
    );
    assert_eq!(marker.copies, ["assets", "postretro.fgd"]);
    assert_eq!(snapshot(&fixture.project().join("tools")), project_before);
    let again = run_without_links(&fixture);
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
}

#[cfg(unix)]
#[test]
fn a_copy_becomes_a_link_once_the_system_allows_one_and_its_source_changes() {
    let fixture = Fixture::new();
    run_without_links(&fixture);
    fixture.write(
        "install/sdk/TrenchBroom/postretro.fgd",
        "// newer classes\n",
    );
    let output = fixture.installed(&[]);
    let folder = fixture.games("Postretro");
    assert_eq!(
        link_target(&folder.join("postretro.fgd")),
        fixture.sdk().join("postretro.fgd")
    );
    // The editor models still match their source, so their copy stays.
    assert_eq!(fixture.marker("Postretro").copies, ["assets"]);
    assert_eq!(
        listed_copies(&output.stdout),
        [folder.join("assets").display().to_string()],
        "{}",
        output.stdout
    );
}

#[test]
fn install_notice_warns_while_trenchbroom_runs_and_notes_unavailable_detection() {
    let fixture = Fixture::new();
    let running = fixture
        .run_with(
            &[],
            &fixture.project(),
            &SystemLinker,
            &Fixed(Detection::Running),
            &|_| Ok(()),
        )
        .unwrap();
    assert!(
        running
            .stderr
            .starts_with("warning: TrenchBroom is running."),
        "{}",
        running.stderr
    );
    assert!(running.stderr.contains("restart it"), "{}", running.stderr);
    assert!(
        running
            .stderr
            .contains("run `postretro trenchbroom install` again"),
        "{}",
        running.stderr
    );
    assert!(
        fixture.games("Postretro").join("GameConfig.cfg").is_file(),
        "writes, then warns"
    );

    let fresh = Fixture::new();
    let unavailable = fresh
        .run_with(
            &[],
            &fresh.project(),
            &SystemLinker,
            &Fixed(Detection::Unavailable),
            &|_| Ok(()),
        )
        .unwrap();
    assert!(
        unavailable.stderr.contains("detection is unavailable"),
        "{}",
        unavailable.stderr
    );
}

#[test]
fn install_reads_a_strict_manifest() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngmae = \"x\"\n");
    let error = fixture.run(&[]).unwrap_err();
    assert!(error.contains("did you mean `game`?"), "{error}");
}
