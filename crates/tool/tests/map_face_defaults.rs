//! New-face defaults come from `postretro.toml` alone: a map edit writes the
//! same bytes whatever TrenchBroom's per-user folder holds, the map code
//! never names that folder, and no compiler, level-format or engine crate
//! reads the project's face defaults. A process test and two source gates.
//!
//! See: context/lib/build_pipeline.md §Edit verbs, §The project marker

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAP: &str = "// Game: Postretro\n// Format: Valve\n// entity 0\n{\n\"classname\" \"worldspawn\"\n\
\"mapversion\" \"220\"\n// brush 0\n{\n\
( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) wall [ 0 -1 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) wall [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) wall [ -1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1\n\
( 64 64 64 ) ( 64 65 64 ) ( 65 64 64 ) wall [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1\n\
( 64 64 64 ) ( 65 64 64 ) ( 64 64 65 ) wall [ -1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
( 64 64 64 ) ( 64 64 65 ) ( 64 65 64 ) wall [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
}\n}\n";

/// A TrenchBroom game config whose face defaults differ from the project's.
const USER_GAME_CONFIG: &str = "{\n\"version\": 9,\n\"name\": \"Postretro\",\n\
\"faceattribs\": { \"defaults\": { \"scale\": [4, 4], \"offset\": [8, 8], \"rotation\": 30 } }\n}\n";

/// Where TrenchBroom keeps its per-user folder under `home`, on every OS
/// it runs on, with `APPDATA` pointed inside `home`.
fn user_folders(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".TrenchBroom"),
        home.join("Library/Application Support/TrenchBroom"),
        home.join("AppData/Roaming/TrenchBroom"),
    ]
}

enum UserFolder {
    /// `HOME` and `APPDATA` unset.
    NoHome,
    Absent,
    Empty,
    /// Holding `games/Postretro/GameConfig.cfg` with other face defaults.
    OtherDefaults,
}

/// `brush box` of a texture the map lacks, in a project whose face defaults
/// set scale 2, with TrenchBroom's per-user folder as `folder` says. The
/// map's bytes after the run.
fn written_with(folder: UserFolder) -> String {
    let temp = tempfile::tempdir().expect("a temp dir");
    let root = fs::canonicalize(temp.path()).expect("the temp dir");
    let project = root.join("project");
    let maps = project.join("content/base/maps");
    fs::create_dir_all(&maps).expect("the maps folder");
    fs::write(
        project.join("postretro.toml"),
        "[package]\nname = \"game\"\nmod = \"base\"\n\
         [trenchbroom.face_defaults]\nscale = [2, 2]\n",
    )
    .expect("the manifest writes");
    let map = maps.join("a.map");
    fs::write(&map, MAP).expect("the map writes");

    let home = root.join("home");
    fs::create_dir_all(&home).expect("a home");
    for user in user_folders(&home) {
        match folder {
            UserFolder::NoHome | UserFolder::Absent => {}
            UserFolder::Empty => fs::create_dir_all(&user).expect("an empty user folder"),
            UserFolder::OtherDefaults => {
                let game = user.join("games/Postretro");
                fs::create_dir_all(&game).expect("a game folder");
                fs::write(game.join("GameConfig.cfg"), USER_GAME_CONFIG).expect("a config");
            }
        }
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_postretro"));
    command
        .current_dir(&root)
        .env("POSTRETRO_MAP_CACHE_DIR", root.join("cache"))
        .args(["map", "brush", "box"])
        .arg(&map)
        .args(["0,0,128..64,64,192", "--texture", "stone/new"]);
    match folder {
        UserFolder::NoHome => command.env_remove("HOME").env_remove("APPDATA"),
        _ => command
            .env("HOME", &home)
            .env("APPDATA", home.join("AppData/Roaming")),
    };
    let output = command.output().expect("the tool runs");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::read_to_string(&map).expect("the map reads")
}

/// Default alignment 7: the per-user folder plays no part.
#[test]
fn default_alignment_ignores_user_games_folder() {
    let expected = written_with(UserFolder::Absent);
    let new_faces: Vec<&str> = expected
        .lines()
        .filter(|line| line.contains(" stone/new "))
        .collect();
    assert_eq!(new_faces.len(), 6, "{expected}");
    assert!(
        new_faces.iter().all(|line| line.ends_with("] 0 2 2")),
        "{expected}"
    );
    for folder in [
        UserFolder::NoHome,
        UserFolder::Empty,
        UserFolder::OtherDefaults,
    ] {
        assert_eq!(written_with(folder), expected);
    }
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Each text file under `directory` holding any of `needles`, with the line
/// and the needle, as `/`-joined paths below the workspace.
fn hits(directory: &Path, needles: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).expect("a source folder reads") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            // Binary files (fixtures, images) are not sources.
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            for (number, line) in text.lines().enumerate() {
                for needle in needles.iter().filter(|needle| line.contains(*needle)) {
                    let relative = path.strip_prefix(workspace()).unwrap_or(&path);
                    let shown: Vec<String> = relative
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    found.push(format!("{}:{}: {needle}", shown.join("/"), number + 1));
                }
            }
        }
    }
    found.sort();
    found
}

/// Default alignment 7: the map code never names TrenchBroom's per-user
/// folder. `trenchbroom install` writes it by design, so the gate covers
/// `src/map/` only.
#[test]
fn no_map_source_names_trenchbrooms_user_games_folder() {
    let needles = [
        ".TrenchBroom",
        "Application Support",
        "APPDATA",
        "AppData",
        "user_folder",
        "trenchbroom::games",
        "trenchbroom-dir",
    ];
    let found = hits(&workspace().join("crates/tool/src/map"), &needles);
    assert!(found.is_empty(), "{found:#?}");
    // The install's own code names the folder, so the needles find it.
    let install = hits(&workspace().join("crates/tool/src/trenchbroom"), &needles);
    assert!(!install.is_empty(), "the gate's needles find nothing");
}

/// The workspace's member crates, as `crates/<name>` paths, from its
/// manifest.
fn members() -> Vec<String> {
    let manifest =
        fs::read_to_string(workspace().join("Cargo.toml")).expect("the workspace manifest");
    let list = manifest
        .split_once("members = [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| list)
        .expect("a members list");
    list.split(',')
        .map(|item| item.trim().trim_matches('"').to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

/// Surface 3: the face defaults are the tool's. No crate but the tool and
/// `xtask` names the reader or its table, the compiler, level-format and
/// engine crates among them, and none depends on the tool's package.
#[test]
fn face_defaults_reader_stays_in_the_tool() {
    let members = members();
    for named in [
        "crates/level-compiler",
        "crates/level-format",
        "crates/postretro",
    ] {
        assert!(
            members.iter().any(|member| member == named),
            "{named}: {members:?}"
        );
    }
    let needles = [
        "face_defaults",
        "FaceDefaults",
        "faceattribs",
        "postretro-cli",
    ];
    let found: Vec<String> = members
        .iter()
        .filter(|member| !["crates/tool", "crates/xtask"].contains(&member.as_str()))
        .flat_map(|member| hits(&workspace().join(member), &needles))
        .collect();
    assert!(found.is_empty(), "{found:#?}");
    let reader = hits(&workspace().join("crates/tool/src/manifest"), &needles);
    assert!(!reader.is_empty(), "the gate's needles find nothing");
}
