//! Where TrenchBroom keeps a user's games, and which names are taken.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::path::PathBuf;

/// The games TrenchBroom 2026.2 ships, by `name` and folder, read from each
/// bundled `GameConfig.cfg` at tag v2026.2. A user folder of either shadows
/// the shipped game for every map that names it.
pub(super) const SHIPPED: [(&str, &str); 15] = [
    ("D-Day Normandy", "DDayNormandy"),
    ("Daikatana", "Daikatana"),
    ("Digital Paint: Paintball 2", "DigitalPaintball2"),
    ("Generic", "Generic"),
    ("Half-Life", "Halflife"),
    ("Heretic 2", "Heretic2"),
    ("Hexen 2", "Hexen2"),
    ("Kingpin", "Kingpin"),
    ("Neverball", "Neverball"),
    ("Quake", "Quake"),
    ("Quake 2", "Quake2"),
    ("Quake 3", "Quake3"),
    ("Quetoo", "Quetoo"),
    ("SoF", "SoF"),
    ("Wrath", "Wrath"),
];

/// The game's folder under `games/`: its name with every character outside
/// ASCII letters, digits, `-` and `_` dropped. Empty when nothing is left.
pub(super) fn folder_name(game: &str) -> String {
    game.chars()
        .filter(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        .collect()
}

/// The shipped game `game` would shadow: one of the same name, or whose
/// folder matches `folder` ignoring case.
pub(super) fn shipped_shadowed(game: &str, folder: &str) -> Option<&'static str> {
    SHIPPED
        .iter()
        .find(|(name, shipped_folder)| *name == game || shipped_folder.eq_ignore_ascii_case(folder))
        .map(|(name, _)| *name)
}

/// Whether two names in one folder name one entry on this host's file
/// system: case folds on macOS and Windows, beyond ASCII as theirs do.
pub(super) fn same_folder(a: &str, b: &str) -> bool {
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

/// Whether `name` is a device name Windows reserves, ignoring case and any
/// extension: no file or folder of that name can exist there.
pub(super) fn windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" => true,
        _ => ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|rest| matches!(rest.as_bytes(), [b'1'..=b'9']))
        }),
    }
}

/// TrenchBroom's per-user folder: Qt's application data location on macOS
/// and Windows, `~/.TrenchBroom` elsewhere (`SystemPaths::userDataDirectory`).
pub(super) fn default_user_folder() -> Result<PathBuf, String> {
    let base = directories::BaseDirs::new().ok_or_else(|| {
        "could not find your home folder to locate TrenchBroom's; name it with \
         --trenchbroom-dir <dir>"
            .to_string()
    })?;
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        Ok(base.data_dir().join("TrenchBroom"))
    } else {
        Ok(base.home_dir().join(".TrenchBroom"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_folder_keeps_ascii_letters_digits_dash_and_underscore() {
        assert_eq!(folder_name("Postretro"), "Postretro");
        assert_eq!(folder_name("My Game!"), "MyGame");
        assert_eq!(folder_name("Générique"), "Gnrique");
        assert_eq!(folder_name("neon-city_2"), "neon-city_2");
        assert_eq!(folder_name("!!"), "");
    }

    #[test]
    fn shipped_game_matches_by_name_or_by_folder_ignoring_case() {
        assert_eq!(
            shipped_shadowed("Half-Life", "Half-Life"),
            Some("Half-Life")
        );
        assert_eq!(
            shipped_shadowed("Half Life", &folder_name("Half Life")),
            Some("Half-Life")
        );
        assert_eq!(shipped_shadowed("quake", "quake"), Some("Quake"));
        assert_eq!(shipped_shadowed("Postretro", "Postretro"), None);
    }

    #[test]
    fn windows_device_names_are_reserved_in_any_case_and_with_any_extension() {
        for name in ["CON", "con", "Aux", "nul.fgd", "COM1", "lpt9.txt", "PRN"] {
            assert!(windows_reserved(name), "{name}");
        }
        for name in ["CONSOLE", "COM0", "COM10", "LPT", "Postretro", "my_con.fgd"] {
            assert!(!windows_reserved(name), "{name}");
        }
    }

    #[test]
    fn user_folder_resolves_per_platform() {
        let folder = default_user_folder().expect("a home folder");
        #[cfg(target_os = "linux")]
        assert_eq!(
            folder,
            PathBuf::from(std::env::var_os("HOME").expect("HOME is set")).join(".TrenchBroom")
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            folder,
            PathBuf::from(std::env::var_os("HOME").expect("HOME is set"))
                .join("Library/Application Support/TrenchBroom")
        );
        #[cfg(target_os = "windows")]
        assert_eq!(
            folder,
            PathBuf::from(std::env::var_os("APPDATA").expect("APPDATA is set")).join("TrenchBroom")
        );
        assert!(folder.is_absolute(), "{}", folder.display());
    }
}
