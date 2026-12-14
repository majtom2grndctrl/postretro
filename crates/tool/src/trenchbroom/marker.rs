//! The marker an install writes in its game folder: which project the
//! folder belongs to, under which game name, and which entries are the
//! install's own. A folder holds one project's install.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::games;

/// TrenchBroom reads only `GameConfig.cfg` and the files it names, so any
/// other name is free.
pub(super) const MARKER_FILE: &str = "postretro-install.toml";

/// The profiles TrenchBroom keeps per game folder. Never the install's.
pub(super) const PROFILES: [&str; 2] = ["CompilationProfiles.cfg", "GameEngineProfiles.cfg"];

const HEADER: &str = "# Written by `postretro trenchbroom install`: the project this TrenchBroom game\n\
                      # folder belongs to, and the entries the install wrote. Do not edit.\n";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Marker {
    /// The project's root, canonical.
    pub(super) project: PathBuf,
    /// The project's manifest, canonical: the project's identity, since one
    /// folder may hold two manifests.
    pub(super) manifest: PathBuf,
    /// The game name the folder was installed under.
    pub(super) game: String,
    /// The install's own entries, by file name.
    pub(super) entries: Vec<String>,
    /// Entries written as copies because the platform refused a link,
    /// sorted, so one outcome always records the same marker.
    #[serde(default)]
    pub(super) copies: Vec<String>,
}

/// What a game folder's marker says.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Found {
    None,
    Unreadable(String),
    Marker(Marker),
}

impl Marker {
    pub(super) fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let body = toml::to_string(self).map_err(|error| {
            format!("record the install marker (a path that is not UTF-8?): {error}")
        })?;
        Ok(format!("{HEADER}{body}").into_bytes())
    }

    /// Whether this marker names the project whose canonical manifest is
    /// `manifest`.
    pub(super) fn names(&self, manifest: &Path) -> bool {
        self.manifest == manifest
    }

    /// The recorded entries the install may remove: plain names, never the
    /// marker or a profile, whatever a hand-edited marker says, in any case
    /// the file system folds to one of them.
    pub(super) fn removable_entries(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str).filter(|entry| {
            let plain = !entry.is_empty()
                && *entry != "."
                && *entry != ".."
                && !entry.contains(['/', '\\', ':']);
            plain
                && !PROFILES
                    .iter()
                    .chain([&MARKER_FILE])
                    .any(|kept| games::same_folder(kept, entry))
        })
    }
}

/// Read `folder`'s marker. A folder that is a link is never read through.
pub(super) fn read(folder: &Path) -> Found {
    let path = folder.join(MARKER_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => match toml::from_str(&text) {
            Ok(marker) => Found::Marker(marker),
            Err(error) => Found::Unreadable(format!("{}: {error}", path.display())),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => Found::None,
        Err(error) => Found::Unreadable(format!("{}: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_reads_back_and_never_offers_a_profile_or_a_path_for_removal() {
        let marker = Marker {
            project: PathBuf::from("/game"),
            manifest: PathBuf::from("/game/postretro.toml"),
            game: "My Game".to_string(),
            entries: vec![
                "GameConfig.cfg".to_string(),
                "assets".to_string(),
                "CompilationProfiles.cfg".to_string(),
                "../escape".to_string(),
                MARKER_FILE.to_string(),
                "GAMEENGINEPROFILES.CFG".to_string(),
            ],
            copies: vec!["assets".to_string()],
        };
        let text = String::from_utf8(marker.to_bytes().unwrap()).unwrap();
        assert_eq!(toml::from_str::<Marker>(&text).unwrap(), marker);
        // Where the file system folds case, a profile in another case is
        // the profile itself.
        let mut removable = vec!["GameConfig.cfg", "assets"];
        if !cfg!(any(target_os = "macos", target_os = "windows")) {
            removable.push("GAMEENGINEPROFILES.CFG");
        }
        assert_eq!(marker.removable_entries().collect::<Vec<_>>(), removable);
    }
}
