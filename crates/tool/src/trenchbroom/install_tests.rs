//! `trenchbroom install` against a temporary SDK, project and TrenchBroom
//! user folder.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::editor_process::{Detection, Detector};

use super::apply::{Linker, SystemLinker};
use super::install::{Output, Seams, execute};
use super::marker::{MARKER_FILE, Marker};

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

fn config(folder: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(folder.join("GameConfig.cfg")).unwrap()).unwrap()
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
    fixture.installed(&[]);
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
    assert_eq!(
        link_target(&folder.join("postretro-sdk.fgd")),
        fixture.sdk().join("postretro.fgd")
    );
    assert_eq!(
        link_target(&folder.join("my_game.fgd")),
        fixture.project().join("tools/my_game.fgd")
    );
    assert_eq!(
        link_target(&folder.join("assets")),
        fixture.sdk().join("assets")
    );

    let marker = fixture.marker("MyGame");
    assert_eq!(marker.project, fixture.project());
    assert_eq!(marker.manifest, fixture.project().join("postretro.toml"));
    assert_eq!(marker.game, "My Game");
    assert!(marker.copies.is_empty());
    assert_eq!(
        fixture.prefs()["Games/My Game/Path"],
        fixture.project().join("content").display().to_string()
    );
}

#[test]
fn install_without_definitions_links_the_sdk_fgd() {
    let fixture = Fixture::new();
    fixture.manifest("[trenchbroom]\ngame = \"Neon\"\n");
    fixture.installed(&[]);
    let folder = fixture.games("Neon");
    assert_eq!(
        link_target(&folder.join("postretro.fgd")),
        fixture.sdk().join("postretro.fgd")
    );
    assert!(fs::symlink_metadata(folder.join("postretro-sdk.fgd")).is_err());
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
    assert_eq!(
        prefs["Games/Postretro/Path"],
        fixture.project().join("content").display().to_string()
    );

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
    assert_eq!(
        steps,
        [format!(
            "  write  {}",
            folder.join("GameConfig.cfg").display()
        )]
    );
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
    fixture.installed(&["--force"]);
    let folder = fixture.games("Postretro");
    for profile in ["CompilationProfiles.cfg", "GameEngineProfiles.cfg"] {
        assert_eq!(fs::read_to_string(folder.join(profile)).unwrap(), PROFILE);
    }
    assert_eq!(config(&folder)["name"], "Postretro");
    assert_eq!(
        link_target(&folder.join("postretro.fgd")),
        fixture.sdk().join("postretro.fgd")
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

// Research P3: the marker first, the preference last.
#[test]
fn stopped_run_completes_without_force_and_leaves_preferences_alone() {
    let fixture = with_every_key();
    fixture.write("tb/Preferences.json", "{\"Games/Quake/Path\": \"/quake\"}");
    let prefs_before = fs::read(fixture.user().join("Preferences.json")).unwrap();
    let ran = Cell::new(0);
    let stop_after_two = |index: usize| {
        ran.set(index);
        if index == 2 {
            Err("stopped".to_string())
        } else {
            Ok(())
        }
    };
    let error = fixture
        .run_with(
            &[],
            &fixture.project(),
            &SystemLinker,
            &Quiet,
            &stop_after_two,
        )
        .unwrap_err();
    assert_eq!(error, "stopped");
    assert!(fixture.games("MyGame").join(MARKER_FILE).is_file());
    assert_eq!(
        fs::read(fixture.user().join("Preferences.json")).unwrap(),
        prefs_before
    );

    let output = fixture.installed(&[]);
    assert!(output.stdout.contains("Installed"), "{}", output.stdout);

    // A stop just before the preference: every entry written, the file as it was.
    let fresh = with_every_key();
    fresh.write("tb/Preferences.json", "{\"Games/Quake/Path\": \"/quake\"}");
    let planned = fresh
        .installed(&["--dry-run"])
        .stdout
        .lines()
        .filter(|line| line.starts_with("  ") && !line.starts_with("       "))
        .count();
    let before_prefs = |index: usize| {
        if index + 1 == planned {
            Err("stopped".to_string())
        } else {
            Ok(())
        }
    };
    fresh
        .run_with(&[], &fresh.project(), &SystemLinker, &Quiet, &before_prefs)
        .unwrap_err();
    assert_eq!(
        fs::read(fresh.user().join("Preferences.json")).unwrap(),
        prefs_before
    );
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

#[test]
fn failed_links_copy_and_the_report_lists_the_copies() {
    let fixture = with_every_key();
    let output = fixture
        .run_with(&[], &fixture.project(), &NoLinks, &Quiet, &|_| Ok(()))
        .expect("installs");
    let folder = fixture.games("MyGame");
    for name in ["postretro-sdk.fgd", "my_game.fgd", "assets"] {
        let entry = folder.join(name);
        assert!(
            !fs::symlink_metadata(&entry)
                .unwrap()
                .file_type()
                .is_symlink(),
            "{name}"
        );
        assert!(
            output.stdout.contains(&entry.display().to_string()),
            "{name}\n{}",
            output.stdout
        );
    }
    assert!(
        output.stdout.contains("goes stale until the next run"),
        "{}",
        output.stdout
    );
    assert_eq!(
        fs::read_to_string(folder.join("assets/models/editor/fog_lamp.obj")).unwrap(),
        "o lamp\n"
    );
    let mut copies = fixture.marker("MyGame").copies;
    copies.sort();
    assert_eq!(copies, ["assets", "my_game.fgd", "postretro-sdk.fgd"]);

    // Where links stay refused, a second run with current copies writes nothing.
    let before = snapshot(&fixture.user());
    let again = fixture
        .run_with(&[], &fixture.project(), &NoLinks, &Quiet, &|_| Ok(()))
        .expect("runs");
    assert!(again.stdout.contains("Up to date"), "{}", again.stdout);
    assert_eq!(snapshot(&fixture.user()), before);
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
