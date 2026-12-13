//! What an install would write, decided before anything is written: every
//! refusal runs here, so a run that refuses, `--dry-run` or not, touches
//! nothing, and a run that would change nothing plans no step.
//!
//! See: context/lib/build_pipeline.md §The project marker

mod folder;

use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::TrenchBroom;

use super::apply::{Step, same_tree};
use super::games;
use super::generate::{self, ASSETS_DIR, CONFIG_FILE, FGD_FILE, SDK_FGD_FILE};
use super::marker::{MARKER_FILE, Marker, PROFILES};
use super::preferences::{self, path_key};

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
    /// Entries an earlier run copied where a link was refused, which still
    /// match their sources and so stay as they are.
    pub(super) kept_copies: Vec<String>,
}

/// One entry the install wants in its folder.
enum Want {
    File(Vec<u8>),
    Link { target: PathBuf, dir: bool },
}

pub(super) fn plan(inputs: &Inputs) -> Result<Plan, String> {
    let game = &inputs.settings.game;
    let manifest = &inputs.manifest;
    let folder_name = checked_folder_name(game)?;
    let wants = wanted_entries(inputs)?;

    let games_dir = inputs.user_folder.join("games");
    let game_folder = games_dir.join(&folder_name);
    let others = folder::others(&games_dir, &folder_name)?;
    if let Some((path, _)) = others
        .iter()
        .find(|(_, other)| other.declares.as_deref() == Some(game.as_str()))
    {
        return Err(format!(
            "{} also declares the TrenchBroom game `{game}`. TrenchBroom loads both and picks one \
             unpredictably, and the install never touches a folder not its own. Rename or remove \
             that game, or set `[trenchbroom] game` to another name; --force does not override this.",
            path.display()
        ));
    }
    let claim = folder::claim(&game_folder, manifest, inputs.force)?;
    if let Some(existing) = &claim.existing {
        check_sources_outside(inputs, &wants, existing)?;
    }

    // A rename within this folder: its marker names this project under
    // another game. A rename across folders: another folder's marker does.
    let renamed_here: Option<String> = claim
        .prior
        .as_ref()
        .filter(|prior| prior.names(manifest) && prior.game != *game)
        .map(|prior| prior.game.clone());
    let former_folders: Vec<(&PathBuf, &Marker)> = others
        .iter()
        .filter_map(|(path, other)| {
            other
                .ours(manifest)
                .filter(|marker| marker.game != *game)
                .map(|marker| (path, marker))
        })
        .collect();
    let mut former_names: Vec<String> = renamed_here.iter().cloned().collect();
    for (_, marker) in &former_folders {
        if !former_names.contains(&marker.game) {
            former_names.push(marker.game.clone());
        }
    }

    let diff = diff_entries(&game_folder, &wants, claim.prior.as_ref(), claim.fresh);
    let wanted_names: Vec<String> = wants.iter().map(|(name, _)| name.clone()).collect();
    // Until the preference is written, a marker keeps the game name the
    // folder recorded, so a run stopped before it still finds the former
    // name's key to remove (research P10).
    let recorded_game = renamed_here.as_deref().unwrap_or(game.as_str());
    let marker_for = |entries: &[String], game: &str| Marker {
        project: inputs.project_root.clone(),
        manifest: manifest.clone(),
        game: game.to_string(),
        entries: entries.to_vec(),
        copies: diff.copies.clone(),
    };
    let finished = marker_for(&wanted_names, game);
    // A path TOML cannot hold refuses here, before anything is written.
    finished.to_bytes().map_err(|error| {
        format!(
            "{error}; the project is at {}. Move it to a path that is valid UTF-8, then run again.",
            inputs.project_root.display()
        )
    })?;

    let marker_path = game_folder.join(MARKER_FILE);
    let on_disk = claim.prior.as_ref().filter(|prior| prior.names(manifest));
    let mut claimed = wanted_names.clone();
    claimed.extend(diff.stale.iter().cloned());
    let first = marker_for(&claimed, recorded_game);
    let first_written = on_disk != Some(&first);

    // The marker first, so a run stopped partway leaves a folder the next
    // run knows as its own (research P3).
    let mut steps = claim.opening;
    if first_written {
        steps.push(Step::Marker {
            path: marker_path.clone(),
            marker: first.clone(),
        });
    }
    steps.extend(claim.profiles);
    // A link may fall back to a copy, or a copy become a link. A marker this
    // run writes is settled to record which (`apply`); with none written,
    // one follows the links.
    let links_planned = diff
        .entries
        .iter()
        .any(|step| matches!(step, Step::Link { .. }));
    // Stale entries go before any entry is written, so a removal can never
    // take a fresh entry that a case-folding file system names alike.
    steps.extend(diff.removals);
    steps.extend(diff.entries);
    let last = marker_for(&wanted_names, recorded_game);
    if last != first || (links_planned && !first_written) {
        steps.push(Step::Marker {
            path: marker_path.clone(),
            marker: last,
        });
    }

    // Then the preference: a run stopped before it leaves the file as it
    // was, and every record of a former name in place for the next run.
    let prefs = preferences::read(&inputs.user_folder)?;
    let content = display_path(&inputs.project_root.join(crate::manifest::CONTENT_DIR));
    if prefs.updated(game, &content, &former_names).is_some() {
        steps.push(Step::Preferences {
            user_folder: inputs.user_folder.clone(),
            path: prefs.path.clone(),
            game: game.clone(),
            content,
            removed: former_names,
        });
    }
    // Last, the records of the former name: the marker takes the new one,
    // and a former folder loses the install's entries and its marker,
    // keeping everything else.
    if renamed_here.is_some() {
        steps.push(Step::Marker {
            path: marker_path,
            marker: finished,
        });
    }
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

    Ok(Plan {
        game_folder,
        steps,
        notes: claim.note.into_iter().collect(),
        kept_copies: diff.kept_copies,
    })
}

/// The game's folder name, refusing a `game` that the folder, the marker or
/// TrenchBroom's preference key could not hold as written.
fn checked_folder_name(game: &str) -> Result<String, String> {
    let rename = "Set `[trenchbroom] game` to another name";
    if game.chars().any(char::is_control) {
        return Err(format!(
            "game `{}` holds a control character, such as a line break, which TrenchBroom's \
             game list and preferences cannot hold. {rename}.",
            game.escape_debug()
        ));
    }
    if game.contains(['/', '\\']) {
        return Err(format!(
            "game `{game}` holds a `/` or `\\`, which TrenchBroom reads as a folder break in its \
             preference key `{}`. {rename}.",
            path_key(game)
        ));
    }
    let folder_name = games::folder_name(game);
    if folder_name.is_empty() {
        return Err(format!(
            "game `{game}` leaves no folder name: a TrenchBroom game folder keeps the name's \
             ASCII letters, digits, `-` and `_`. Set `[trenchbroom] game` to a name holding some."
        ));
    }
    if games::windows_reserved(&folder_name) {
        return Err(format!(
            "game `{game}` makes the folder `{folder_name}`, a device name Windows reserves; the \
             install refuses it on every system, so a project installs alike everywhere. {rename}."
        ));
    }
    if let Some(shipped) = games::shipped_shadowed(game, &folder_name) {
        return Err(format!(
            "game `{game}` would shadow `{shipped}`, a game TrenchBroom ships, for every map that \
             names it. {rename}; --force does not override this."
        ));
    }
    Ok(folder_name)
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
        // Names compare with case folded on every system, so a project
        // refuses or installs alike on Linux, macOS and Windows.
        let reserved = [FGD_FILE, SDK_FGD_FILE, MARKER_FILE, CONFIG_FILE, ASSETS_DIR];
        let mut names: Vec<(String, &String)> = Vec::new();
        for entry in &settings.definitions {
            let name = entry.rsplit('/').next().unwrap_or(entry).to_string();
            let folded = name.to_lowercase();
            let listed = |what: &str| format!("`{entry}` under `[trenchbroom] definitions` {what}");
            if reserved
                .iter()
                .chain(PROFILES.iter())
                .any(|kept| kept.to_lowercase() == folded)
            {
                return Err(listed(&format!(
                    "is named `{name}`, a name the install keeps for its own entry; rename the file"
                )));
            }
            if games::windows_reserved(&name) {
                return Err(listed(&format!(
                    "is named `{name}`, a device name Windows reserves; the install refuses it on \
                     every system, so rename the file"
                )));
            }
            if name.contains('"') {
                return Err(listed(
                    "holds a `\"`, which an FGD `@include` cannot quote; rename the file",
                ));
            }
            if let Some((_, other)) = names.iter().find(|(seen, _)| seen.to_lowercase() == folded) {
                if *other == entry {
                    return Err(listed("is listed twice; remove one"));
                }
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

/// Refuses a link's source, or the SDK's game, lying inside the game folder:
/// the install replaces the folder's entries, so it would remove the source
/// and then link to what it removed.
fn check_sources_outside(
    inputs: &Inputs,
    wants: &[(String, Want)],
    game_folder: &Path,
) -> Result<(), String> {
    let mut sources = vec![inputs.sdk.clone()];
    for (_, want) in wants {
        if let Want::Link { target, .. } = want {
            sources.push(fs::canonicalize(target).unwrap_or_else(|_| target.clone()));
        }
    }
    match sources
        .iter()
        .find(|source| source.starts_with(game_folder))
    {
        Some(inside) => Err(format!(
            "{} lies inside the game folder {}, whose entries the install replaces: it would \
             remove the file and then link to it. Move it out of TrenchBroom's games folder (the \
             SDK's game back to `sdk/TrenchBroom/` under its install); --force does not override \
             this.",
            inside.display(),
            game_folder.display()
        )),
        None => Ok(()),
    }
}

/// The steps that bring the folder's entries to `wants`.
struct Diff {
    /// The prior marker's entries the project no longer wants.
    stale: Vec<String>,
    removals: Vec<Step>,
    entries: Vec<Step>,
    /// The entries the marker records as copies, sorted as `apply` keeps
    /// them, so an unchanged run plans no marker write.
    copies: Vec<String>,
    kept_copies: Vec<String>,
}

/// Diff `wants` against the folder. A `fresh` folder starts empty this run,
/// so nothing at its paths now counts; names compare as the file system
/// does.
fn diff_entries(
    game_folder: &Path,
    wants: &[(String, Want)],
    prior: Option<&Marker>,
    fresh: bool,
) -> Diff {
    let wanted = |entry: &str| {
        wants
            .iter()
            .any(|(name, _)| games::same_folder(name, entry))
    };
    let stale: Vec<String> = prior
        .into_iter()
        .flat_map(Marker::removable_entries)
        .filter(|entry| !wanted(entry))
        .map(str::to_string)
        .collect();
    let removals = stale
        .iter()
        .map(|entry| Step::Remove {
            path: game_folder.join(entry),
        })
        .collect();
    let prior_copies: &[String] = prior
        .map(|prior| prior.copies.as_slice())
        .unwrap_or_default();

    let mut entries = Vec::new();
    let mut copies = Vec::new();
    let mut kept_copies = Vec::new();
    for (name, want) in wants {
        let path = game_folder.join(name);
        let was_copy = prior_copies
            .iter()
            .any(|copy| games::same_folder(copy, name));
        match want {
            Want::File(bytes) => {
                let current = (!fresh)
                    .then(|| {
                        fs::symlink_metadata(&path)
                            .is_ok_and(|meta| meta.is_file())
                            .then(|| fs::read(&path).ok())
                            .flatten()
                    })
                    .flatten();
                if current.as_ref() != Some(bytes) {
                    entries.push(Step::Write {
                        path,
                        bytes: bytes.clone(),
                    });
                }
            }
            Want::Link { target, dir } => {
                let linked = !fresh
                    && fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink())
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
                entries.push(Step::Link {
                    path,
                    target: target.clone(),
                    dir: *dir,
                });
            }
        }
    }
    copies.sort();
    copies.dedup();
    Diff {
        stale,
        removals,
        entries,
        copies,
        kept_copies,
    }
}

/// A path as TrenchBroom writes one: the host's separator, and no `\\?\`
/// prefix, which `canonicalize` adds on Windows.
pub(super) fn display_path(path: &Path) -> String {
    without_verbatim_prefix(&path.display().to_string())
}

/// `text` without Windows' verbatim prefix: `\\?\C:\x` reads `C:\x`, and
/// `\\?\UNC\server\share` reads `\\server\share`.
pub(super) fn without_verbatim_prefix(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_names_the_folder_marker_or_preference_key_cannot_hold_refuse() {
        for (game, says) in [
            ("My\nGame", "control character"),
            ("Tab\tGame", "control character"),
            ("Mods/Game", "`/` or `\\`"),
            ("Mods\\Game", "`/` or `\\`"),
            ("CON", "device name Windows reserves"),
            ("Lpt1", "device name Windows reserves"),
            ("A.U.X", "device name Windows reserves"),
            ("!!", "leaves no folder name"),
            ("Quake", "a game TrenchBroom ships"),
        ] {
            let error = checked_folder_name(game).unwrap_err();
            assert!(error.contains(says), "{game:?}: {error}");
            assert!(error.contains("`[trenchbroom] game`"), "{game:?}: {error}");
        }
        assert_eq!(checked_folder_name("Console").unwrap(), "Console");
        assert_eq!(checked_folder_name("My Game!").unwrap(), "MyGame");
    }

    #[test]
    fn verbatim_prefixes_read_as_trenchbroom_and_cmd_write_paths() {
        assert_eq!(without_verbatim_prefix(r"\\?\C:\Games\x"), r"C:\Games\x");
        assert_eq!(
            without_verbatim_prefix(r"\\?\UNC\server\share\x"),
            r"\\server\share\x"
        );
        assert_eq!(without_verbatim_prefix("/home/x"), "/home/x");
    }
}
