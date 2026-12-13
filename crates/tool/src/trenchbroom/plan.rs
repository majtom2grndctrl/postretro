//! What an install would write, decided before anything is written: every
//! refusal runs here, so a run that refuses, `--dry-run` or not, touches
//! nothing, and a run that would change nothing plans no step.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::TrenchBroom;

use super::apply::{Step, same_tree};
use super::games;
use super::generate::{self, ASSETS_DIR, CONFIG_FILE, FGD_FILE, SDK_FGD_FILE};
use super::marker::{self, Found, MARKER_FILE, Marker, PROFILES};
use super::preferences;

/// Everything an install reads, resolved: paths absolute, the project's
/// canonical, so one project reached by three paths is one project.
pub(super) struct Inputs {
    pub(super) project_root: PathBuf,
    pub(super) manifest: PathBuf,
    pub(super) mod_name: String,
    pub(super) settings: TrenchBroom,
    /// The SDK's `sdk/TrenchBroom/`, canonical.
    pub(super) sdk: PathBuf,
    pub(super) user_folder: PathBuf,
    pub(super) force: bool,
}

pub(super) struct Plan {
    pub(super) game_folder: PathBuf,
    pub(super) steps: Vec<Step>,
    /// Said whether or not anything is written.
    pub(super) notes: Vec<String>,
    /// Entries left as copies from an earlier run, which go stale until the
    /// next run.
    pub(super) kept_copies: Vec<String>,
}

/// How the game folder stands before the install.
enum Folder {
    Absent,
    /// A link, as a hand install made; never read or written through.
    Link(PathBuf),
    Real {
        marker: Found,
        holds_files: bool,
    },
}

/// One entry the install wants in its folder.
enum Want {
    File(Vec<u8>),
    Link { target: PathBuf, dir: bool },
}

pub(super) fn plan(inputs: &Inputs) -> Result<Plan, String> {
    let game = &inputs.settings.game;
    let folder_name = games::folder_name(game);
    if folder_name.is_empty() {
        return Err(format!(
            "game `{game}` leaves no folder name: a TrenchBroom game folder keeps the name's \
             ASCII letters, digits, `-` and `_`. Set `[trenchbroom] game` to a name holding some."
        ));
    }
    if let Some(shipped) = games::shipped_shadowed(game, &folder_name) {
        return Err(format!(
            "game `{game}` would shadow `{shipped}`, a game TrenchBroom ships, for every map that \
             names it. Set `[trenchbroom] game` to another name; --force does not override this."
        ));
    }
    let wants = wanted_entries(inputs)?;

    let games_dir = inputs.user_folder.join("games");
    let game_folder = games_dir.join(&folder_name);
    let mut notes = Vec::new();
    let others = other_folders(&games_dir, &folder_name)?;
    if let Some((folder, _)) = others
        .iter()
        .find(|(_, other)| other.declares.as_deref() == Some(game))
    {
        return Err(format!(
            "{} also declares the TrenchBroom game `{game}`. TrenchBroom loads both and picks one \
             unpredictably, and the install never touches a folder not its own. Rename or remove \
             that game, or set `[trenchbroom] game` to another name; --force does not override this.",
            folder.display()
        ));
    }

    let folder = survey(&game_folder)?;
    let mut steps = Vec::new();
    // The marker this folder already holds that the install may build on:
    // its entries are the install's own, and its copies need no re-copy.
    let mut prior: Option<Marker> = None;
    let refuse = |what: String| {
        format!(
            "{what}\nTo install beside it, set `[trenchbroom] game` in {} to another name; to \
             take the folder for this project, run again with --force.",
            inputs.manifest.display()
        )
    };
    match folder {
        Folder::Absent => steps.push(Step::CreateFolder {
            path: game_folder.clone(),
        }),
        Folder::Link(target) => {
            if !inputs.force {
                return Err(refuse(format!(
                    "{} is a link to {}, as a hand install made, not a folder this install wrote. \
                     With --force it becomes a real folder, keeping copies of the compilation \
                     and engine profiles.",
                    game_folder.display(),
                    target.display()
                )));
            }
            let profiles = PROFILES
                .iter()
                .filter_map(|name| {
                    fs::read(game_folder.join(name))
                        .ok()
                        .map(|bytes| (*name, bytes))
                })
                .collect::<Vec<_>>();
            steps.push(Step::Remove {
                path: game_folder.clone(),
            });
            steps.push(Step::CreateFolder {
                path: game_folder.clone(),
            });
            for (name, bytes) in profiles {
                steps.push(Step::Write {
                    path: game_folder.join(name),
                    bytes,
                });
            }
        }
        Folder::Real {
            marker: Found::Marker(found),
            ..
        } if found.names(&inputs.manifest) => {
            prior = Some(found);
        }
        Folder::Real {
            marker: Found::Marker(found),
            ..
        } if !found.manifest.exists() => {
            notes.push(format!(
                "note: {} was installed for {}, which no longer exists, as when a project moves; \
                 this project takes it.",
                game_folder.display(),
                found.manifest.display()
            ));
            prior = Some(found);
        }
        Folder::Real {
            marker: Found::Marker(found),
            ..
        } => {
            if !inputs.force {
                return Err(refuse(format!(
                    "{} holds the TrenchBroom game of another project, {}; this project is {}.",
                    game_folder.display(),
                    found.manifest.display(),
                    inputs.manifest.display()
                )));
            }
        }
        Folder::Real {
            marker: Found::Unreadable(error),
            ..
        } => {
            if !inputs.force {
                return Err(refuse(format!(
                    "{} holds an install marker that does not read ({error}).",
                    game_folder.display()
                )));
            }
        }
        Folder::Real {
            marker: Found::None,
            holds_files,
        } => {
            if holds_files && !inputs.force {
                return Err(refuse(format!(
                    "{} holds files but no install marker, as a game installed by hand does. \
                     With --force the install writes its own entries and leaves the rest, the \
                     compilation and engine profiles among them.",
                    game_folder.display()
                )));
            }
        }
    }

    // Former names: every marker naming this project under another game.
    let mut former_names: Vec<String> = Vec::new();
    if let Some(prior) = prior
        .as_ref()
        .filter(|prior| prior.names(&inputs.manifest) && prior.game != *game)
    {
        former_names.push(prior.game.clone());
    }
    let former_folders: Vec<(&PathBuf, &Marker)> = others
        .iter()
        .filter_map(|(path, other)| other.ours(&inputs.manifest).map(|marker| (path, marker)))
        .collect();
    for (_, marker) in &former_folders {
        if marker.game != *game && !former_names.contains(&marker.game) {
            former_names.push(marker.game.clone());
        }
    }

    // The folder's entries. The marker goes first, so a run stopped partway
    // leaves a folder the next run knows as its own.
    let prior_entries: Vec<String> = prior
        .as_ref()
        .map(|prior| prior.removable_entries().map(str::to_string).collect())
        .unwrap_or_default();
    let prior_copies: Vec<String> = prior
        .as_ref()
        .map(|prior| prior.copies.clone())
        .unwrap_or_default();
    let mut entry_steps = Vec::new();
    let mut copies = Vec::new();
    let mut kept_copies = Vec::new();
    for (name, want) in &wants {
        let path = game_folder.join(name);
        let was_copy = prior_copies.contains(name);
        match want {
            Want::File(bytes) => {
                let current = fs::symlink_metadata(&path)
                    .is_ok_and(|meta| meta.is_file())
                    .then(|| fs::read(&path).ok())
                    .flatten();
                if current.as_ref() != Some(bytes) {
                    entry_steps.push(Step::Write {
                        path,
                        bytes: bytes.clone(),
                    });
                }
            }
            Want::Link { target, dir } => {
                let linked = fs::symlink_metadata(&path)
                    .is_ok_and(|meta| meta.file_type().is_symlink())
                    && fs::read_link(&path).is_ok_and(|current| current == *target);
                if linked {
                    continue;
                }
                if was_copy && same_tree(target, &path) {
                    copies.push(name.clone());
                    kept_copies.push(name.clone());
                    continue;
                }
                if was_copy {
                    copies.push(name.clone());
                }
                entry_steps.push(Step::Link {
                    path,
                    target: target.clone(),
                    dir: *dir,
                });
            }
        }
    }
    let wanted_names: Vec<String> = wants.iter().map(|(name, _)| name.clone()).collect();
    let stale: Vec<&String> = prior_entries
        .iter()
        .filter(|entry| !wanted_names.contains(entry))
        .collect();
    for entry in &stale {
        entry_steps.push(Step::Remove {
            path: game_folder.join(entry),
        });
    }
    let mut claimed = wanted_names.clone();
    claimed.extend(stale.iter().map(|entry| (*entry).clone()));
    let marker_for = |entries: Vec<String>| Marker {
        project: inputs.project_root.clone(),
        manifest: inputs.manifest.clone(),
        game: game.clone(),
        entries,
        copies: copies.clone(),
    };
    let marker_path = game_folder.join(MARKER_FILE);
    let on_disk = match &prior {
        Some(prior) if prior.names(&inputs.manifest) => Some(prior.clone()),
        _ => None,
    };
    let first = marker_for(claimed);
    let first_written = on_disk.as_ref() != Some(&first);
    if first_written {
        steps.push(Step::Marker {
            path: marker_path.clone(),
            marker: first.clone(),
        });
    }
    // A link may fall back to a copy, or a copy become a link. A marker this
    // run writes is settled to record which (`apply`); with none written,
    // one follows the links.
    let links_planned = entry_steps
        .iter()
        .any(|step| matches!(step, Step::Link { .. }));
    steps.extend(entry_steps);
    let last = marker_for(wanted_names);
    if last != first || (links_planned && !first_written) {
        steps.push(Step::Marker {
            path: marker_path,
            marker: last,
        });
    }

    // A former folder keeps everything but the install's entries and marker.
    for (folder, marker) in &former_folders {
        for entry in marker.removable_entries() {
            steps.push(Step::Remove {
                path: folder.join(entry),
            });
        }
        steps.push(Step::Remove {
            path: folder.join(MARKER_FILE),
        });
    }

    // The preference last: a run stopped before it leaves the file as it was.
    let prefs = preferences::read(&inputs.user_folder)?;
    let content = display_path(&inputs.project_root.join(crate::manifest::CONTENT_DIR));
    if let Some(bytes) = prefs.updated(game, &content, &former_names) {
        steps.push(Step::Preferences {
            path: prefs.path.clone(),
            bytes,
            game: game.clone(),
            content,
            removed: former_names,
        });
    }

    Ok(Plan {
        game_folder,
        steps,
        notes,
        kept_copies,
    })
}

/// The entries the folder should hold, by name, in write order. Each
/// project FGD is checked here, before anything is written.
fn wanted_entries(inputs: &Inputs) -> Result<Vec<(String, Want)>, String> {
    let sdk_config = inputs.sdk.join(CONFIG_FILE);
    let sdk_text = fs::read_to_string(&sdk_config)
        .map_err(|error| format!("read {}: {error}", sdk_config.display()))?;
    let settings = &inputs.settings;
    let config = generate::config(
        &sdk_text,
        &settings.game,
        &inputs.mod_name,
        &settings.face_defaults,
    )
    .map_err(|error| {
        format!(
            "{} cannot be read as a game config: {error}",
            sdk_config.display()
        )
    })?;
    let sdk_fgd = inputs.sdk.join(FGD_FILE);
    let sdk_link = |target: PathBuf, dir: bool| Want::Link { target, dir };

    let mut wants = vec![(CONFIG_FILE.to_string(), Want::File(config))];
    if settings.definitions.is_empty() {
        wants.push((FGD_FILE.to_string(), sdk_link(sdk_fgd, false)));
    } else {
        let mut names: Vec<(String, &String)> = Vec::new();
        for entry in &settings.definitions {
            let name = entry.rsplit('/').next().unwrap_or(entry).to_string();
            let listed = |what: &str| format!("`{entry}` under `[trenchbroom] definitions` {what}");
            if [FGD_FILE, SDK_FGD_FILE, MARKER_FILE, CONFIG_FILE]
                .iter()
                .chain(PROFILES.iter())
                .any(|reserved| games::same_folder(reserved, &name))
            {
                return Err(listed(&format!(
                    "is named `{name}`, a name the install keeps for its own entry; rename the file"
                )));
            }
            if name.contains('"') {
                return Err(listed(
                    "holds a `\"`, which an FGD `@include` cannot quote; rename the file",
                ));
            }
            if let Some((_, other)) = names
                .iter()
                .find(|(seen, _)| games::same_folder(seen, &name))
            {
                return Err(listed(&format!(
                    "shares the file name `{name}` with `{other}`; both land in one game folder, \
                     so rename one"
                )));
            }
            if !inputs.project_root.join(entry).is_file() {
                return Err(listed(&format!(
                    "is not a file ({})",
                    inputs.project_root.join(entry).display()
                )));
            }
            names.push((name, entry));
        }
        let includes: Vec<String> = names.iter().map(|(name, _)| name.clone()).collect();
        let fgd = generate::fgd(&display_path(&inputs.manifest), &includes);
        wants.push((FGD_FILE.to_string(), Want::File(fgd)));
        wants.push((SDK_FGD_FILE.to_string(), sdk_link(sdk_fgd, false)));
        for (name, entry) in names {
            wants.push((name, sdk_link(inputs.project_root.join(entry), false)));
        }
    }
    wants.push((
        ASSETS_DIR.to_string(),
        sdk_link(inputs.sdk.join(ASSETS_DIR), true),
    ));
    Ok(wants)
}

/// Another folder under `games/`: the game its config declares, and its
/// install marker. A folder that is a link holds no marker the install
/// reads.
struct Other {
    declares: Option<String>,
    marker: Found,
}

impl Other {
    fn ours(&self, manifest: &Path) -> Option<&Marker> {
        match &self.marker {
            Found::Marker(marker) if marker.names(manifest) => Some(marker),
            _ => None,
        }
    }
}

fn other_folders(games_dir: &Path, current: &str) -> Result<Vec<(PathBuf, Other)>, String> {
    let Ok(entries) = fs::read_dir(games_dir) else {
        return Ok(Vec::new());
    };
    let mut others = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("list {}: {error}", games_dir.display()))?;
        let name = entry.file_name();
        if games::same_folder(&name.to_string_lossy(), current) {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let is_link = fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink());
        let declares = fs::read_to_string(path.join(CONFIG_FILE))
            .ok()
            .and_then(|text| declared_name(&text));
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

fn survey(game_folder: &Path) -> Result<Folder, String> {
    let Ok(meta) = fs::symlink_metadata(game_folder) else {
        return Ok(Folder::Absent);
    };
    if meta.file_type().is_symlink() {
        let target = fs::read_link(game_folder).unwrap_or_default();
        return Ok(Folder::Link(target));
    }
    if !meta.is_dir() {
        return Err(format!(
            "{} is a file where TrenchBroom's game folder belongs; move it aside",
            game_folder.display()
        ));
    }
    let holds_files = fs::read_dir(game_folder)
        .map_err(|error| format!("list {}: {error}", game_folder.display()))?
        .next()
        .is_some();
    Ok(Folder::Real {
        marker: marker::read(game_folder),
        holds_files,
    })
}

/// A path as TrenchBroom writes one: the host's separator, and no `\\?\`
/// prefix, which `canonicalize` adds on Windows.
pub(super) fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => rest.to_string(),
        _ => text,
    }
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
}
