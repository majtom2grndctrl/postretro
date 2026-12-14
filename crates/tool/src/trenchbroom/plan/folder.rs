//! How TrenchBroom's `games/` stands before an install: whether the game
//! folder is the project's to write, and what the folders beside it declare.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::trenchbroom::apply::{Step, is_scratch};
use crate::trenchbroom::games;
use crate::trenchbroom::generate::CONFIG_FILE;
use crate::trenchbroom::marker::{self, Found, Marker, PROFILES};

/// What the game folder's state lets the install build on, once it may.
pub(super) struct Claim {
    /// Steps that give the install a real folder: create it, or replace a
    /// link with one. The first marker follows them.
    pub(super) opening: Vec<Step>,
    /// The profiles a linked folder's target held, copied in after the
    /// first marker.
    pub(super) profiles: Vec<Step>,
    /// The marker the folder holds that the install builds on: its entries
    /// are the install's own, and its copies need no re-copy.
    pub(super) prior: Option<Marker>,
    pub(super) note: Option<String>,
    /// The folder starts empty this run, so every entry is planned.
    pub(super) fresh: bool,
    /// The folder, canonical, when it stands as a real folder: no link
    /// source may be, or lie under, one of the install's entries in it.
    pub(super) existing: Option<PathBuf>,
}

/// How the game folder stands before the install.
enum Folder {
    Absent,
    /// A link, as a hand install made; never written through.
    Link(PathBuf),
    Real {
        marker: Found,
        holds_files: bool,
    },
}

/// Decide whether the install may write `game_folder` for the project whose
/// canonical manifest is `manifest`, refusing as the brief's one-project
/// rule says.
pub(super) fn claim(game_folder: &Path, manifest: &Path, force: bool) -> Result<Claim, String> {
    let refuse = |what: String| {
        format!(
            "{what}\nTo install beside it, set `[trenchbroom] game` in {} to another name; to \
             take the folder for this project, run again with --force.",
            manifest.display()
        )
    };
    let mut claim = Claim {
        opening: Vec::new(),
        profiles: Vec::new(),
        prior: None,
        note: None,
        fresh: false,
        existing: None,
    };
    let (marker, holds_files) = match survey(game_folder)? {
        Folder::Absent => {
            claim.opening.push(Step::CreateFolder {
                path: game_folder.to_path_buf(),
            });
            claim.fresh = true;
            return Ok(claim);
        }
        Folder::Link(target) => {
            if !force {
                return Err(refuse(format!(
                    "{} is a link to {}, as a hand install made, not a folder this install wrote. \
                     With --force it becomes a real folder, keeping copies of the compilation \
                     and engine profiles.",
                    game_folder.display(),
                    target.display()
                )));
            }
            claim.opening = vec![
                Step::Remove {
                    path: game_folder.to_path_buf(),
                },
                Step::CreateFolder {
                    path: game_folder.to_path_buf(),
                },
            ];
            // The profiles follow the first marker, so a run stopped after
            // it is resumed without --force. A stop between the link's
            // removal and the profile writes loses only the copies: the
            // profiles keep their bytes at the link's former target.
            for name in PROFILES {
                let path = game_folder.join(name);
                match fs::read(&path) {
                    Ok(bytes) => claim.profiles.push(Step::Write { path, bytes }),
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err(format!(
                            "read {} to keep it: {error}. Make it readable, then run again.",
                            path.display()
                        ));
                    }
                }
            }
            // The link goes and a fresh folder stands in its place, so
            // nothing the link reaches counts as the install's.
            claim.fresh = true;
            return Ok(claim);
        }
        Folder::Real {
            marker,
            holds_files,
        } => (marker, holds_files),
    };
    claim.existing = Some(
        fs::canonicalize(game_folder)
            .map_err(|error| format!("resolve {}: {error}", game_folder.display()))?,
    );
    match marker {
        Found::Marker(found) if found.names(manifest) => claim.prior = Some(found),
        Found::Marker(found) if !found.manifest.exists() => {
            claim.note = Some(format!(
                "note: {} was installed for {}, which no longer exists, as when a project moves; \
                 this project takes it.",
                game_folder.display(),
                found.manifest.display()
            ));
            claim.prior = Some(found);
        }
        Found::Marker(found) => {
            if !force {
                return Err(refuse(format!(
                    "{} holds the TrenchBroom game of another project, {}; this project is {}.",
                    game_folder.display(),
                    found.manifest.display(),
                    manifest.display()
                )));
            }
        }
        Found::Unreadable(error) => {
            if !force {
                return Err(refuse(format!(
                    "{} holds an install marker that does not read ({error}).",
                    game_folder.display()
                )));
            }
        }
        Found::None => {
            if holds_files && !force {
                return Err(refuse(format!(
                    "{} holds files but no install marker, as a game installed by hand does. \
                     With --force the install writes its own entries and leaves the rest, the \
                     compilation and engine profiles among them.",
                    game_folder.display()
                )));
            }
        }
    }
    Ok(claim)
}

/// Only a folder that is not there reads as absent; any other error refuses,
/// since a folder the install cannot inspect may hold anything.
fn survey(game_folder: &Path) -> Result<Folder, String> {
    let meta = match fs::symlink_metadata(game_folder) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Folder::Absent),
        Err(error) => return Err(cannot_inspect(game_folder, &error)),
    };
    if meta.file_type().is_symlink() {
        let target =
            fs::read_link(game_folder).map_err(|error| cannot_inspect(game_folder, &error))?;
        return Ok(Folder::Link(target));
    }
    if !meta.is_dir() {
        return Err(format!(
            "{} is a file where TrenchBroom's game folder belongs; move it aside",
            game_folder.display()
        ));
    }
    let mut holds_files = false;
    for entry in fs::read_dir(game_folder).map_err(|error| cannot_inspect(game_folder, &error))? {
        let entry = entry.map_err(|error| cannot_inspect(game_folder, &error))?;
        if !is_litter(&entry.file_name().to_string_lossy()) {
            holds_files = true;
            break;
        }
    }
    Ok(Folder::Real {
        marker: marker::read(game_folder),
        holds_files,
    })
}

/// What a file manager or an interrupted install leaves in any folder: no
/// sign that someone installed a game there by hand.
fn is_litter(name: &str) -> bool {
    matches!(
        games::fold(name).as_str(),
        ".ds_store" | "thumbs.db" | "desktop.ini"
    ) || is_scratch(name)
}

fn cannot_inspect(path: &Path, error: &std::io::Error) -> String {
    format!(
        "cannot inspect {} ({error}). TrenchBroom keeps its games under this folder: make it a \
         folder you can read and write, or name another TrenchBroom folder with \
         --trenchbroom-dir <dir>.",
        path.display()
    )
}

/// Another folder under `games/`: the game its config declares, and its
/// install marker. A folder that is a link holds no marker the install
/// reads.
pub(super) struct Other {
    pub(super) declares: Option<String>,
    marker: Found,
}

impl Other {
    /// The folder's marker, when it names the project whose canonical
    /// manifest is `manifest`.
    pub(super) fn ours(&self, manifest: &Path) -> Option<&Marker> {
        match &self.marker {
            Found::Marker(marker) if marker.names(manifest) => Some(marker),
            _ => None,
        }
    }
}

/// Every folder under `games_dir` but `current`, by path. A `games/` not
/// there holds none; one the install cannot list refuses.
pub(super) fn others(games_dir: &Path, current: &str) -> Result<Vec<(PathBuf, Other)>, String> {
    let entries = match fs::read_dir(games_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(cannot_inspect(games_dir, &error)),
    };
    let mut others = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| cannot_inspect(games_dir, &error))?;
        let name = entry.file_name();
        if games::same_folder(&name.to_string_lossy(), current) {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let is_link = fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink());
        let declares = declares(&path);
        let marker = if is_link {
            Found::None
        } else {
            marker::read(&path)
        };
        others.push((path, Other { declares, marker }));
    }
    others.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(others)
}

/// The game `folder`'s config declares, if it holds one that reads.
pub(super) fn declares(folder: &Path) -> Option<String> {
    fs::read_to_string(folder.join(CONFIG_FILE))
        .ok()
        .and_then(|text| declared_name(&text))
}

/// A game config's `name`. TrenchBroom's own configs are not always JSON
/// (`Generic`'s keys are bare), so past a JSON parse this takes the first
/// `name` key followed by a quoted string.
fn declared_name(text: &str) -> Option<String> {
    if let Ok(serde_json::Value::Object(config)) = serde_json::from_str(text) {
        return config
            .get("name")
            .and_then(|name| name.as_str())
            .map(str::to_string);
    }
    let mut rest = text;
    while let Some(at) = rest.find("name") {
        let before = rest[..at].chars().next_back();
        let after = rest[at + 4..].trim_start_matches('"').trim_start();
        rest = &rest[at + 4..];
        if before.is_some_and(|character| character.is_alphanumeric() || character == '_') {
            continue;
        }
        let Some(value) = after.strip_prefix(':').map(str::trim_start) else {
            continue;
        };
        if let Some(quoted) = value.strip_prefix('"') {
            return quoted.split('"').next().map(str::to_string);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_name_reads_json_and_bare_key_configs() {
        assert_eq!(
            declared_name("{\"version\": 9, \"name\": \"Postretro\"}").as_deref(),
            Some("Postretro")
        );
        assert_eq!(
            declared_name("{\n    version: 9,\n    name: \"Generic\",\n}").as_deref(),
            Some("Generic")
        );
        assert_eq!(declared_name("{ \"filename\": \"x\" }"), None);
    }

    #[test]
    fn litter_and_scratch_files_are_not_a_hand_install() {
        for name in [
            ".DS_Store",
            "Thumbs.db",
            "DESKTOP.INI",
            ".GameConfig.cfg.postretro-412.tmp",
        ] {
            assert!(is_litter(name), "{name}");
        }
        for name in [
            "GameConfig.cfg",
            "CompilationProfiles.cfg",
            ".x.postretro-.tmp",
        ] {
            assert!(!is_litter(name), "{name}");
        }
    }
}
