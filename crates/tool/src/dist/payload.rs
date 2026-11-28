//! Payload tree assembly, completion tracking, and verification.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use super::remove::remove_tree;
use super::resolve::{EntryExt, Resolved, is_prm_filename};

pub(crate) const MARKER_NAME: &str = ".dist-incomplete";

/// Replace any prior payload with an empty root carrying the completion marker.
///
/// The previous payload is renamed aside and then deleted. Once the rename has
/// succeeded the payload root is free, so a delete that fails costs the run
/// nothing but disk: it is reported as a warning, the leftover keeps its
/// `.deleting-` name, and the next run collects it.
pub(crate) fn replace_payload_root(
    output_root: &Path,
    payload_root: &Path,
    package_name: &str,
    outstanding: &[String],
) -> Result<(), String> {
    fs::create_dir_all(output_root).map_err(|error| {
        format!(
            "stage 5: create output root {}: {error}",
            output_root.display()
        )
    })?;
    for warning in clear_stale_stage_five_siblings(output_root, package_name)? {
        eprintln!("{warning}");
    }

    if payload_root.exists() {
        let aside = unused_aside_path(output_root, package_name);
        let warning = set_existing_payload_aside_with(payload_root, &aside, remove_tree, |path| {
            write_marker(path, output_root, package_name, "stage 5", outstanding)
        })?;
        if let Some(warning) = warning {
            eprintln!("{warning}");
        }
    }

    fs::create_dir_all(payload_root).map_err(|error| {
        format!(
            "stage 5: create payload root {}: {error}",
            payload_root.display()
        )
    })?;
    write_marker(
        payload_root,
        output_root,
        package_name,
        "stage 5",
        outstanding,
    )
}

/// The prefix every set-aside payload's name starts with.
fn aside_prefix(package_name: &str) -> String {
    format!(".{package_name}.deleting-")
}

/// A set-aside name nothing holds yet. A leftover the sweep above could not
/// remove may already carry this process's id, and a rename onto it would fail.
fn unused_aside_path(output_root: &Path, package_name: &str) -> PathBuf {
    let base = format!("{}{}", aside_prefix(package_name), std::process::id());
    let mut aside = output_root.join(&base);
    let mut suffix = 1u32;
    while fs::symlink_metadata(&aside).is_ok() {
        aside = output_root.join(format!("{base}-{suffix}"));
        suffix += 1;
    }
    aside
}

/// Move the existing payload aside and delete it, returning a warning when the
/// delete fails.
///
/// A failed delete leaves a partial tree. It is marked incomplete where it
/// lies, so nothing that reads the completion gate takes it for a finished
/// payload, and it is not moved back: the payload root belongs to the run that
/// is about to fill it. Only a leftover that cannot even be marked fails the run.
fn set_existing_payload_aside_with<RemoveTree, MarkPartial>(
    payload_root: &Path,
    aside: &Path,
    remove_tree: RemoveTree,
    mark_partial: MarkPartial,
) -> Result<Option<String>, String>
where
    RemoveTree: FnOnce(&Path) -> io::Result<()>,
    MarkPartial: FnOnce(&Path) -> Result<(), String>,
{
    rename_aside(payload_root, aside)?;

    let Err(remove_error) = remove_tree(aside) else {
        return Ok(None);
    };
    if let Err(marker_error) = mark_partial(aside) {
        return Err(format!(
            "stage 5: remove old payload {} aside {} failed: {remove_error}; mark partial payload at {} failed: {marker_error}",
            payload_root.display(),
            aside.display(),
            aside.display()
        ));
    }
    Ok(Some(leftover_warning(aside, &remove_error)))
}

/// The warning for a set-aside payload that could not be deleted.
fn leftover_warning(aside: &Path, error: &io::Error) -> String {
    format!(
        "warning: stage 5: the previous payload was moved aside to {} but could not be fully \
         removed: {error}. This run's payload is not affected. The leftover is not a payload — \
         do not send it. The next run removes it, or delete it by hand.",
        aside.display()
    )
}

/// How many times the move-aside is attempted before it gives up, and the base
/// delay between attempts (it grows linearly with the attempt number).
const RENAME_ASIDE_ATTEMPTS: u32 = 5;
const RENAME_ASIDE_BACKOFF: Duration = Duration::from_millis(150);

/// Move the existing payload aside, retrying briefly past a transient lock.
///
/// Windows refuses to rename a directory while any program holds a handle
/// *inside* it — an open file-browser window showing a subfolder, a shell whose
/// current directory is under it, or an engine or tool still running from it —
/// and reports it as an access denial rather than a sharing violation. Antivirus
/// and the search indexer also take brief handles on freshly written files, so a
/// first denial is frequently transient; a bounded retry rides those out. A
/// denial that survives every attempt is a program that is still holding the
/// payload open, so the final message names that cause and its remedy instead of
/// surfacing a bare "Access is denied".
fn rename_aside(payload_root: &Path, aside: &Path) -> Result<(), String> {
    rename_aside_with(
        payload_root,
        aside,
        || fs::rename(payload_root, aside),
        std::thread::sleep,
    )
}

fn rename_aside_with<Rename, Sleep>(
    payload_root: &Path,
    aside: &Path,
    mut rename: Rename,
    mut sleep: Sleep,
) -> Result<(), String>
where
    Rename: FnMut() -> io::Result<()>,
    Sleep: FnMut(Duration),
{
    let mut attempt = 1;
    loop {
        match rename() {
            Ok(()) => return Ok(()),
            Err(error) if is_lock_denial(&error) && attempt < RENAME_ASIDE_ATTEMPTS => {
                sleep(RENAME_ASIDE_BACKOFF * attempt);
                attempt += 1;
            }
            Err(error) if is_lock_denial(&error) => {
                return Err(format!(
                    "stage 5: rename payload root {} aside to {}: {error}; another program is \
                     holding a handle inside the existing payload, so it cannot be moved aside to \
                     be replaced — commonly a file-browser window open inside it, a shell whose \
                     current directory is under it, or an engine or tool still running from it. \
                     Close whatever is browsing or running under {} and re-run.",
                    payload_root.display(),
                    aside.display(),
                    payload_root.display(),
                ));
            }
            Err(error) => {
                return Err(format!(
                    "stage 5: rename payload root {} aside to {}: {error}",
                    payload_root.display(),
                    aside.display()
                ));
            }
        }
    }
}

/// Whether a rename error looks like a program holding the directory open.
///
/// `PermissionDenied` is the portable signal; on Windows the two raw codes that
/// carry this — `ERROR_ACCESS_DENIED` (5, how a held descendant handle surfaces)
/// and `ERROR_SHARING_VIOLATION` (32) — are matched directly so a future
/// `ErrorKind` remapping cannot quietly drop them.
fn is_lock_denial(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
        || matches!(error.raw_os_error(), Some(5) | Some(32))
}

/// Remove what an earlier run left beside the payload root, returning a warning
/// for each set-aside payload that still cannot be removed.
///
/// A leftover set-aside payload does not block this run — the payload root is
/// separate — so it never fails one. A stale marker temporary is a single file
/// in the output root this run is about to write its own marker through, so a
/// failure to remove that one is an error.
fn clear_stale_stage_five_siblings(
    output_root: &Path,
    package_name: &str,
) -> Result<Vec<String>, String> {
    let deleting_prefix = aside_prefix(package_name);
    let marker_prefix = format!(".{package_name}.marker-");
    let mut warnings = Vec::new();
    for entry in fs::read_dir(output_root).map_err(|error| {
        format!(
            "stage 5: scan output root {}: {error}",
            output_root.display()
        )
    })? {
        let entry = entry.map_err(|error| format!("stage 5: read output root entry: {error}"))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&deleting_prefix) {
            if let Err(error) = remove_path(&entry.path()) {
                warnings.push(leftover_warning(&entry.path(), &error));
            }
        } else if name.starts_with(&marker_prefix) && name.ends_with(".tmp") {
            remove_path(&entry.path()).map_err(|error| {
                format!(
                    "stage 5: remove stale sibling {}: {error}",
                    entry.path().display()
                )
            })?;
        }
    }
    Ok(warnings)
}

pub(crate) fn write_marker(
    destination_root: &Path,
    output_root: &Path,
    package_name: &str,
    stage: &str,
    outstanding: &[String],
) -> Result<(), String> {
    let mut contents = String::from(stage);
    contents.push('\n');
    for output in outstanding {
        contents.push_str(output);
        contents.push('\n');
    }

    let temporary = output_root.join(format!(".{package_name}.marker-{}.tmp", std::process::id()));
    fs::write(&temporary, contents).map_err(|error| {
        format!(
            "{stage}: write marker temporary {}: {error}",
            temporary.display()
        )
    })?;
    fs::rename(&temporary, destination_root.join(MARKER_NAME)).map_err(|error| {
        format!(
            "{stage}: install marker into {}: {error}",
            destination_root.join(MARKER_NAME).display()
        )
    })
}

pub(super) fn remove_if_exists(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("stage 5: remove {}: {error}", path.display())),
    }
}

/// Return whether a working-tree path must not enter the payload tree.
pub(super) fn should_exclude(path: &Path, mod_root: &Path, emitted: EntryExt) -> bool {
    if has_component(path, ".build-caches")
        || has_component_pair(path, "maps", "autosave")
        || matches!(
            file_name(path),
            Some(".gitignore" | ".gitkeep" | ".DS_Store")
        )
        || is_build_scratch(file_name(path).unwrap_or_default())
        || matches!(
            extension(path),
            Some("map" | "ts" | "md" | "prl" | "js" | "bsp")
        )
    {
        return true;
    }

    if extension(path) != Some("luau") {
        return false;
    }

    let Ok(relative) = path.strip_prefix(mod_root) else {
        return false;
    };
    if relative.starts_with("scripts") {
        return true;
    }

    emitted == EntryExt::Js && relative.components().count() == 1
}

/// Copy a content tree while excluding source-only and stale generated files.
pub(super) fn copy_filtered_tree(
    source: &Path,
    destination: &Path,
    mod_root: &Path,
    emitted: EntryExt,
) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|error| {
        format!(
            "stage 5: create destination tree {}: {error}",
            destination.display()
        )
    })?;
    let entries = fs::read_dir(source)
        .map_err(|error| format!("stage 5: read source tree {}: {error}", source.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("stage 5: read source tree entry: {error}"))?;
        let source_path = entry.path();
        if should_exclude(&source_path, mod_root, emitted) {
            continue;
        }

        let destination_path = destination.join(entry.file_name());
        let file_type = entry.file_type().map_err(|error| {
            format!(
                "stage 5: inspect source tree entry {}: {error}",
                source_path.display()
            )
        })?;
        if file_type.is_dir() {
            copy_filtered_tree(&source_path, &destination_path, mod_root, emitted)?;
        } else if file_type.is_file() {
            fs::copy(&source_path, &destination_path).map_err(|error| {
                format!(
                    "stage 5: copy {} to {}: {error}",
                    source_path.display(),
                    destination_path.display()
                )
            })?;
        } else {
            return Err(format!(
                "stage 5: refuse non-regular source tree entry {}",
                source_path.display()
            ));
        }
    }
    Ok(())
}

/// Copy completed material-mip files. A missing source directory is an empty success.
pub(super) fn copy_prm_tree(source: &Path, destination: &Path) -> Result<usize, String> {
    fs::create_dir_all(destination).map_err(|error| {
        format!(
            "stage 7: create materials directory {}: {error}",
            destination.display()
        )
    })?;

    let entries = match fs::read_dir(source) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => {
            return Err(format!(
                "stage 7: read materials {}: {error}",
                source.display()
            ));
        }
    };

    let mut copied = 0;
    for entry in entries {
        let entry = entry.map_err(|error| format!("stage 7: read material entry: {error}"))?;
        let file_type = entry.file_type().map_err(|error| {
            format!(
                "stage 7: inspect material entry {}: {error}",
                entry.path().display()
            )
        })?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if file_type.is_file() && is_prm_filename(name) {
            fs::copy(entry.path(), destination.join(name)).map_err(|error| {
                format!("stage 7: copy material {}: {error}", entry.path().display())
            })?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// Verify that the finished payload contains only released runtime artifacts.
pub(super) fn sweep_payload(
    payload_root: &Path,
    mod_root: &Path,
    emitted: EntryExt,
    resolved: &[Resolved],
) -> Result<(), String> {
    let payload_mod_root = payload_root.join(mod_root);
    verify_entry_script_set(&payload_mod_root, emitted)?;

    let mut prls = BTreeSet::new();
    let materials_root = payload_root.join("baked").join("materials");
    sweep_tree(payload_root, payload_root, &materials_root, &mut prls)?;

    let expected_prls = resolved
        .iter()
        .map(|resolved| mod_root.join(&resolved.output))
        .collect();
    if prls != expected_prls {
        return Err(format!(
            "payload sweep: .prl set differs from resolved outputs; found {prls:?}, expected {expected_prls:?}"
        ));
    }
    Ok(())
}

/// Count regular files and their total byte size under a payload root.
pub(crate) fn count_payload(root: &Path) -> Result<(u64, u64), String> {
    let mut files = 0;
    let mut bytes = 0;
    count_payload_tree(root, &mut files, &mut bytes)?;
    Ok((files, bytes))
}

fn count_payload_tree(directory: &Path, files: &mut u64, bytes: &mut u64) -> Result<(), String> {
    for entry in fs::read_dir(directory)
        .map_err(|error| format!("count payload directory {}: {error}", directory.display()))?
    {
        let entry = entry.map_err(|error| format!("read payload directory entry: {error}"))?;
        let path = entry.path();
        if path.is_dir() {
            count_payload_tree(&path, files, bytes)?;
        } else {
            let metadata = fs::metadata(&path)
                .map_err(|error| format!("read payload file {}: {error}", path.display()))?;
            *files += 1;
            *bytes += metadata.len();
        }
    }
    Ok(())
}

fn sweep_tree(
    payload_root: &Path,
    directory: &Path,
    materials_root: &Path,
    prls: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("payload sweep: read {}: {error}", directory.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("payload sweep: read directory entry: {error}"))?;
        let path = entry.path();
        let relative = path.strip_prefix(payload_root).map_err(|error| {
            format!(
                "payload sweep: derive payload-relative path for {}: {error}",
                path.display()
            )
        })?;
        if is_sweep_forbidden(relative) {
            return Err(format!(
                "payload sweep: forbidden source artifact {}",
                relative.display()
            ));
        }
        let file_type = entry
            .file_type()
            .map_err(|error| format!("payload sweep: inspect {}: {error}", path.display()))?;
        if file_type.is_dir() {
            sweep_tree(payload_root, &path, materials_root, prls)?;
            continue;
        }
        if !file_type.is_file() {
            return Err(format!(
                "payload sweep: refuse non-regular payload entry {}",
                path.display()
            ));
        }
        if extension(relative) == Some("prl") {
            prls.insert(relative.to_path_buf());
        }
        if path.starts_with(materials_root)
            && !is_prm_filename(file_name(&path).unwrap_or_default())
        {
            return Err(format!(
                "payload sweep: invalid material mip filename {}",
                relative.display()
            ));
        }
    }
    Ok(())
}

fn verify_entry_script_set(mod_root: &Path, emitted: EntryExt) -> Result<(), String> {
    let js = mod_root.join(EntryExt::Js.file_name());
    let luau = mod_root.join(EntryExt::Luau.file_name());
    let exact_set = match emitted {
        EntryExt::Js => js.is_file() && !luau.exists(),
        EntryExt::Luau => luau.is_file() && !js.exists(),
    };
    if exact_set {
        Ok(())
    } else {
        Err(format!(
            "payload sweep: mod root {} must contain only {}",
            mod_root.display(),
            emitted.file_name()
        ))
    }
}

fn is_sweep_forbidden(path: &Path) -> bool {
    has_component_pair(path, "maps", "autosave")
        || matches!(file_name(path), Some(".DS_Store"))
        || is_pack_lock(file_name(path).unwrap_or_default())
        || is_build_scratch(file_name(path).unwrap_or_default())
        || matches!(extension(path), Some("map" | "ts" | "md" | "bsp"))
}

/// Whether `name` is one of `prl-build`'s publication locks, `.<name>.prl.pack.lock`.
///
/// Matched by name rather than by extension: the leading dot and the compound
/// `.prl.pack.lock` suffix mean `Path::extension` reports a bare `lock`, which
/// would both miss the shape that identifies these files and catch unrelated
/// ones. See [`remove_pack_locks`] for why a distribution carries none.
pub(crate) fn is_pack_lock(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".prl.pack.lock")
}

/// Whether `name` is scratch a compiler writes beside its output and then
/// renames into place or deletes: `prl-build`'s `.<name>.prl.pack-*.tmp` and
/// `.<name>.prl.cluster-sh-*.spool`, and the texture baker's
/// `<name>.tmp.<pid>`. Only a killed bake leaves one behind, and the author's
/// tree is where it lands — so a copy would otherwise ship it.
///
/// Matched by these exact shapes, like [`is_pack_lock`], rather than by a bare
/// `tmp` extension that a mod could legitimately use.
pub(crate) fn is_build_scratch(name: &str) -> bool {
    let prl_scratch = name.starts_with('.')
        && ((name.contains(".prl.pack-") && name.ends_with(".tmp"))
            || (name.contains(".prl.cluster-sh-") && name.ends_with(".spool")));
    let texture_scratch = name.rsplit_once(".tmp.").is_some_and(|(stem, pid)| {
        !stem.is_empty() && !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit())
    });
    prl_scratch || texture_scratch
}

/// Delete every publication lock the level bakes left inside a distribution.
///
/// `prl-build` writes `.<name>.prl.pack.lock` beside each `.prl` and keeps it
/// deliberately — `crates/level-compiler/src/pack.rs` explains that unlinking it
/// would let a waiter hold the old inode while a new compiler locks a freshly
/// created one, so the compiler must go on leaving it behind. Packaging is
/// nonetheless the right place to remove it: stage 6 bakes straight into the
/// payload, *after* the assembly copy filter has run, so the filter never sees
/// these files; and nothing recompiles a shipped `.prl` in place, while a modder
/// who rebakes inside an SDK bundle simply recreates the lock on demand. The
/// sweep refusal above is what stops a later change reintroducing them.
pub(crate) fn remove_pack_locks(payload_root: &Path) -> Result<usize, String> {
    let mut removed = 0;
    remove_pack_locks_in(payload_root, &mut removed)?;
    Ok(removed)
}

fn remove_pack_locks_in(directory: &Path, removed: &mut usize) -> Result<(), String> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "remove publication locks: read {}: {error}",
                directory.display()
            ));
        }
    };
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("remove publication locks: read entry: {error}"))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|error| {
            format!(
                "remove publication locks: inspect {}: {error}",
                path.display()
            )
        })?;
        if file_type.is_dir() {
            remove_pack_locks_in(&path, removed)?;
            continue;
        }
        if is_pack_lock(entry.file_name().to_str().unwrap_or_default()) {
            fs::remove_file(&path)
                .map_err(|error| format!("remove publication lock {}: {error}", path.display()))?;
            *removed += 1;
        }
    }
    Ok(())
}

fn extension(path: &Path) -> Option<&str> {
    path.extension().and_then(OsStr::to_str)
}

fn file_name(path: &Path) -> Option<&str> {
    path.file_name().and_then(OsStr::to_str)
}

fn has_component(path: &Path, expected: &str) -> bool {
    path.components().any(|component| match component {
        Component::Normal(value) => value == OsStr::new(expected),
        _ => false,
    })
}

fn has_component_pair(path: &Path, first: &str, second: &str) -> bool {
    let components: Vec<_> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(value) => value.to_str(),
            _ => None,
        })
        .collect();
    components
        .windows(2)
        .any(|pair| pair[0] == first && pair[1] == second)
}

fn remove_path(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_dir() {
        remove_tree(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use std::cell::Cell;
    use std::time::Duration;

    use super::{
        EntryExt, MARKER_NAME, Resolved, copy_prm_tree, is_build_scratch, is_pack_lock,
        remove_pack_locks, rename_aside_with, replace_payload_root,
        set_existing_payload_aside_with, should_exclude, sweep_payload, unused_aside_path,
        write_marker,
    };

    /// The published mod root these sweep tests build under. A distribution now
    /// honors the project's declared mod root; the sweep only cares that it is a
    /// two-component path, so this stands in for whatever a project names.
    const PAYLOAD_MOD_ROOT: &str = "content/base";

    /// Build the smallest payload the sweep accepts: one baked level and the
    /// emitted entry script at the published mod root.
    fn swept_payload(root: &Path) -> Vec<Resolved> {
        let mod_dir = root.join(PAYLOAD_MOD_ROOT).join("maps");
        fs::create_dir_all(&mod_dir).expect("payload mod root created");
        fs::write(
            root.join(PAYLOAD_MOD_ROOT).join(EntryExt::Js.file_name()),
            "entry",
        )
        .expect("entry script written");
        fs::write(mod_dir.join("demo.prl"), "baked").expect("level written");
        vec![Resolved {
            output: "maps/demo.prl".to_string(),
            source: PathBuf::from("unused.map"),
            args: Vec::new(),
            lightmap_density: 0.04,
        }]
    }

    /// `prl-build` names its publication lock `.<name>.prl.pack.lock`. The
    /// leading dot with a compound suffix means `Path::extension` reports a bare
    /// `lock`, so an extension check would both miss the shape that identifies
    /// these files and catch unrelated ones.
    #[test]
    fn pack_locks_are_recognized_by_name_not_by_extension() {
        assert!(is_pack_lock(".demo.prl.pack.lock"));
        assert!(is_pack_lock(".campaign-test.prl.pack.lock"));

        assert!(
            !is_pack_lock("demo.prl.pack.lock"),
            "the leading dot is part of the name"
        );
        assert!(!is_pack_lock(".demo.prl"));
        assert!(!is_pack_lock("settings.lock"));
        assert!(!is_pack_lock(".prl.pack.lock.txt"));
    }

    /// Stage 6 bakes straight into the payload, after the copy filter has run,
    /// so packaging is the only place these can be caught. They may sit at any
    /// depth, under any level name.
    #[test]
    fn packaging_removes_every_publication_lock_at_any_depth() {
        let root = unique_temp_dir();
        let maps = root.join(PAYLOAD_MOD_ROOT).join("maps");
        let nested = maps.join("episode2");
        fs::create_dir_all(&nested).expect("payload tree created");
        fs::write(maps.join(".demo.prl.pack.lock"), "lock").unwrap();
        fs::write(nested.join(".deep.prl.pack.lock"), "lock").unwrap();
        fs::write(maps.join("demo.prl"), "baked").unwrap();

        assert_eq!(remove_pack_locks(&root), Ok(2));
        assert!(!maps.join(".demo.prl.pack.lock").exists());
        assert!(!nested.join(".deep.prl.pack.lock").exists());
        assert!(maps.join("demo.prl").is_file(), "the level itself stays");

        // Idempotent: a payload with none reports none rather than failing.
        assert_eq!(remove_pack_locks(&root), Ok(0));
        remove_temp_dir(&root);
    }

    /// Removal alone would be a fix a later change could silently undo, so the
    /// sweep refuses the pattern outright.
    #[test]
    fn the_sweep_refuses_a_payload_that_still_carries_a_lock() {
        let root = unique_temp_dir();
        let resolved = swept_payload(&root);
        assert!(
            sweep_payload(&root, Path::new(PAYLOAD_MOD_ROOT), EntryExt::Js, &resolved).is_ok(),
            "the clean payload is the control"
        );

        fs::write(
            root.join(PAYLOAD_MOD_ROOT)
                .join("maps")
                .join(".demo.prl.pack.lock"),
            "lock",
        )
        .unwrap();
        let error = sweep_payload(&root, Path::new(PAYLOAD_MOD_ROOT), EntryExt::Js, &resolved)
            .expect_err("a lock in the payload is a forbidden artifact");
        assert!(error.contains(".demo.prl.pack.lock"), "{error}");
        remove_temp_dir(&root);
    }

    #[test]
    fn build_scratch_is_recognized_by_its_exact_shapes() {
        for name in [
            ".demo.prl.pack-a1B2c3.tmp",
            ".demo.prl.cluster-sh-XyZ09.spool",
            "wall_n.prm.tmp.4812",
        ] {
            assert!(is_build_scratch(name), "{name}");
        }
        for name in [
            "notes.tmp",
            "demo.prl.pack-a1.tmp",
            ".demo.prl",
            "archive.spool",
            "wall.prm.tmp.",
            ".tmp.123",
            "wall.prm.tmp.12a",
        ] {
            assert!(!is_build_scratch(name), "{name}");
        }
    }

    /// A killed bake leaves its scratch in the author's tree, which the copy
    /// would otherwise carry into the payload.
    #[test]
    fn should_exclude_rejects_scratch_a_killed_bake_left_behind() {
        let root = mod_root();
        for name in [
            ".demo.prl.pack-a1B2c3.tmp",
            ".demo.prl.cluster-sh-XyZ09.spool",
        ] {
            let path = root.join("maps").join(name);
            assert!(should_exclude(&path, &root, EntryExt::Js), "{path:?}");
        }
    }

    #[test]
    fn the_sweep_refuses_a_payload_that_still_carries_build_scratch() {
        let root = unique_temp_dir();
        let resolved = swept_payload(&root);
        fs::write(
            root.join(PAYLOAD_MOD_ROOT)
                .join("maps")
                .join(".demo.prl.cluster-sh-XyZ09.spool"),
            "scratch",
        )
        .unwrap();
        let error = sweep_payload(&root, Path::new(PAYLOAD_MOD_ROOT), EntryExt::Js, &resolved)
            .expect_err("scratch in the payload is a forbidden artifact");
        assert!(
            error.contains(".demo.prl.cluster-sh-XyZ09.spool"),
            "{error}"
        );
        remove_temp_dir(&root);
    }

    /// The marker's format is read by tooling outside this crate, so it is a
    /// contract rather than a convenience: the stage line first, then one
    /// outstanding level per line as a mod-root-relative `maps/<name>.prl` with
    /// `/` separators — unchanged by where the payload publishes the mod.
    #[test]
    fn completion_marker_names_the_stage_then_one_relative_level_per_line() {
        let root = unique_temp_dir();
        let payload_root = root.join("postretro-dev");
        fs::create_dir_all(&payload_root).expect("payload root created");

        write_marker(
            &payload_root,
            &root,
            "postretro-dev",
            "stage 6",
            &["maps/arena.prl".to_string(), "maps/e1m1.prl".to_string()],
        )
        .expect("marker written");

        assert_eq!(
            fs::read_to_string(payload_root.join(MARKER_NAME)).expect("marker readable"),
            "stage 6\nmaps/arena.prl\nmaps/e1m1.prl\n"
        );

        // A finished run's marker still carries its status line, so a truncated
        // write stays detectable.
        write_marker(&payload_root, &root, "postretro-dev", "stage 7", &[])
            .expect("final marker written");
        assert_eq!(
            fs::read_to_string(payload_root.join(MARKER_NAME)).expect("marker readable"),
            "stage 7\n"
        );
        remove_temp_dir(&root);
    }

    fn mod_root() -> PathBuf {
        PathBuf::from("content/dev")
    }

    #[test]
    fn should_exclude_rejects_source_and_stale_output_extensions() {
        let root = mod_root();
        for extension in ["map", "ts", "md", "prl", "js", "bsp"] {
            let path = root.join("maps").join(format!("example.{extension}"));
            assert!(should_exclude(&path, &root, EntryExt::Js), "{path:?}");
        }
    }

    #[test]
    fn should_exclude_rejects_autosave_and_metadata_entries() {
        let root = mod_root();
        assert!(should_exclude(
            &root.join("nested/maps/autosave/preview.png"),
            &root,
            EntryExt::Js
        ));
        for name in [".build-caches", ".gitignore", ".gitkeep", ".DS_Store"] {
            assert!(
                should_exclude(&root.join(name), &root, EntryExt::Js),
                "{name}"
            );
        }
    }

    #[test]
    fn should_exclude_scopes_luau_to_the_mod_entry_branch_and_scripts_directory() {
        let root = mod_root();
        assert!(should_exclude(
            &root.join("start-script.luau"),
            &root,
            EntryExt::Js
        ));
        assert!(!should_exclude(
            &root.join("start-script.luau"),
            &root,
            EntryExt::Luau
        ));
        assert!(should_exclude(
            &root.join("scripts/level.luau"),
            &root,
            EntryExt::Js
        ));
        assert!(should_exclude(
            &root.join("scripts/level.luau"),
            &root,
            EntryExt::Luau
        ));
    }

    #[test]
    fn should_exclude_preserves_runtime_asset_extensions() {
        let root = mod_root();
        for extension in [
            "png", "gltf", "glb", "bin", "wav", "json", "jpg", "txt", "ttf",
        ] {
            let path = root.join("assets").join(format!("example.{extension}"));
            assert!(!should_exclude(&path, &root, EntryExt::Js), "{path:?}");
        }
    }

    #[test]
    fn copy_prm_tree_creates_empty_destination_for_absent_source() {
        let root = unique_temp_dir();
        let source = root.join("missing-materials");
        let destination = root.join("payload/baked/materials");

        let copied = copy_prm_tree(&source, &destination).expect("absent source succeeds");

        assert_eq!(copied, 0);
        assert!(destination.is_dir());
        assert_eq!(
            fs::read_dir(&destination)
                .expect("destination readable")
                .count(),
            0
        );
        remove_temp_dir(&root);
    }

    #[test]
    fn marker_failure_leaves_partial_payload_aside() {
        let root = unique_temp_dir();
        let payload_root = root.join("postretro-dev");
        let aside = root.join(".postretro-dev.deleting-test");
        fs::create_dir_all(&payload_root).expect("payload root created");
        fs::write(payload_root.join("retained.txt"), "retained")
            .expect("retained payload file written");
        fs::write(payload_root.join("removed.txt"), "removed")
            .expect("removed payload file written");

        let result = set_existing_payload_aside_with(
            &payload_root,
            &aside,
            |partial| {
                fs::remove_file(partial.join("removed.txt"))?;
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "simulated partial removal",
                ))
            },
            |_| Err("simulated marker failure".to_string()),
        );

        let error = result.expect_err("marker failure rejects replacement");
        assert!(
            !payload_root.exists(),
            "partial payload must not be restored"
        );
        assert_eq!(
            fs::read_to_string(aside.join("retained.txt")).expect("retained payload readable"),
            "retained"
        );
        assert!(!aside.join("removed.txt").exists());
        assert!(!aside.join(MARKER_NAME).exists());
        assert!(error.contains(&aside.display().to_string()));
        assert!(error.contains("simulated marker failure"));
        remove_temp_dir(&root);
    }

    /// Once the old payload is aside, the payload root is free for the run that
    /// is about to fill it. A delete that fails must not fail that run or put
    /// the partial tree back: it warns, naming the leftover, and marks the
    /// leftover incomplete so the completion gate never reads it as finished.
    #[test]
    fn a_failed_delete_of_the_old_payload_warns_and_leaves_the_root_free() {
        let root = unique_temp_dir();
        let payload_root = root.join("postretro-dev");
        let aside = root.join(".postretro-dev.deleting-test");
        fs::create_dir_all(payload_root.join("tools")).expect("payload root created");
        fs::write(payload_root.join("tools").join("stuck"), "stuck").expect("file written");

        let result = set_existing_payload_aside_with(
            &payload_root,
            &aside,
            |_| Err(io::Error::from(io::ErrorKind::DirectoryNotEmpty)),
            |partial| write_marker(partial, &root, "postretro-dev", "stage 5", &[]),
        );

        let warning = result
            .expect("a failed cleanup does not fail the run")
            .expect("a failed cleanup is reported");
        assert!(warning.starts_with("warning:"), "{warning}");
        assert!(warning.contains(&aside.display().to_string()), "{warning}");
        assert!(!payload_root.exists(), "the payload root is free");
        assert!(aside.join("tools").join("stuck").is_file());
        assert_eq!(
            fs::read_to_string(aside.join(MARKER_NAME)).expect("leftover is marked"),
            "stage 5\n"
        );
        remove_temp_dir(&root);
    }

    /// The whole replace on a real tree: the old payload goes, a leftover an
    /// earlier run could not delete is collected, and the new root starts with
    /// nothing in it but the marker.
    #[test]
    fn replacing_a_payload_collects_an_earlier_runs_leftover() {
        let root = unique_temp_dir();
        let payload_root = root.join("postretro-dev");
        fs::create_dir_all(payload_root.join("core")).expect("old payload created");
        fs::write(payload_root.join("core").join("old.txt"), "old").expect("file written");
        let leftover = root.join(".postretro-dev.deleting-1");
        let nested = leftover.join("tools").join("target");
        fs::create_dir_all(&nested).expect("leftover created");
        fs::write(nested.join("stuck.rlib"), "stuck").expect("file written");
        // The shape a plain recursive delete cannot clear, where the platform
        // has one: a directory its owner cannot write.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&nested, fs::Permissions::from_mode(0o555))
                .expect("directory made read-only");
        }

        replace_payload_root(&root, &payload_root, "postretro-dev", &[])
            .expect("the payload root is replaced");

        assert!(!leftover.exists(), "the leftover is collected");
        let entries: Vec<_> = fs::read_dir(&root)
            .expect("output root readable")
            .map(|entry| entry.expect("entry readable").file_name())
            .collect();
        assert_eq!(entries, ["postretro-dev"], "nothing else is left behind");
        let contents: Vec<_> = fs::read_dir(&payload_root)
            .expect("payload root readable")
            .map(|entry| entry.expect("entry readable").file_name())
            .collect();
        assert_eq!(contents, [MARKER_NAME]);
        remove_temp_dir(&root);
    }

    /// A leftover that survived the sweep may carry this process's id. The
    /// rename must not land on it.
    #[test]
    fn the_set_aside_name_avoids_a_leftover_that_already_holds_it() {
        let root = unique_temp_dir();
        let first = unused_aside_path(&root, "postretro-dev");
        assert!(
            first
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".postretro-dev.deleting-"))
        );
        fs::create_dir_all(&first).expect("leftover created");

        let second = unused_aside_path(&root, "postretro-dev");
        assert_ne!(first, second);
        assert!(!second.exists());
        assert!(
            second
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".postretro-dev.deleting-")),
            "still a name the next run's sweep collects"
        );
        remove_temp_dir(&root);
    }

    /// Antivirus and the search indexer take brief handles on freshly written
    /// files, so the move-aside must survive a denial that clears on its own
    /// rather than failing the whole distribution on the first one.
    #[test]
    fn rename_aside_retries_a_transient_lock_then_succeeds() {
        let attempts = Cell::new(0u32);
        let sleeps = Cell::new(0u32);
        let result = rename_aside_with(
            Path::new("payload"),
            Path::new("aside"),
            || {
                let seen = attempts.get();
                attempts.set(seen + 1);
                if seen < 2 {
                    Err(io::Error::from_raw_os_error(5))
                } else {
                    Ok(())
                }
            },
            |_: Duration| sleeps.set(sleeps.get() + 1),
        );

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(attempts.get(), 3, "two denials then one success");
        assert_eq!(sleeps.get(), 2, "one backoff before each retry");
    }

    /// A denial that survives every attempt is a program still holding the
    /// payload open, so the message must name that cause and the payload path
    /// rather than surfacing a bare access-denied.
    #[test]
    fn rename_aside_reports_the_holder_when_the_denial_persists() {
        let attempts = Cell::new(0u32);
        let result = rename_aside_with(
            Path::new("dist/postretro-sdk"),
            Path::new("dist/.aside"),
            || {
                attempts.set(attempts.get() + 1);
                Err(io::Error::from_raw_os_error(5))
            },
            |_: Duration| {},
        );

        let error = result.expect_err("a persistent denial fails");
        assert_eq!(attempts.get(), super::RENAME_ASIDE_ATTEMPTS);
        assert!(
            error.contains("holding a handle inside the existing payload"),
            "{error}"
        );
        assert!(error.contains("postretro-sdk"), "{error}");
    }

    /// The retry is scoped to lock denials: an unrelated failure is reported at
    /// once, with no wasted backoff.
    #[test]
    fn rename_aside_does_not_retry_an_unrelated_error() {
        let attempts = Cell::new(0u32);
        let result = rename_aside_with(
            Path::new("payload"),
            Path::new("aside"),
            || {
                attempts.set(attempts.get() + 1);
                Err(io::Error::new(io::ErrorKind::NotFound, "gone"))
            },
            |_: Duration| panic!("an unrelated error must not sleep or retry"),
        );

        assert!(result.is_err());
        assert_eq!(attempts.get(), 1);
    }

    fn remove_temp_dir(root: &Path) {
        for attempt in 0..3 {
            match fs::remove_dir_all(root) {
                Ok(()) => return,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return,
                Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty && attempt < 2 => {}
                Err(error) => panic!("temporary tree {} removed: {error}", root.display()),
            }
        }
        unreachable!("last cleanup attempt returns or panics");
    }

    fn unique_temp_dir() -> PathBuf {
        // Tests run in parallel and macOS clocks tick in microseconds, so the
        // timestamp alone collides; the counter keeps names unique in-process.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time follows Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "postretro_dist_payload_{}_{}_{}",
            std::process::id(),
            unique,
            sequence
        ));
        fs::create_dir_all(&path).expect("temporary tree created");
        path
    }

    #[test]
    fn should_exclude_does_not_treat_non_mod_luau_as_mod_source() {
        let root = mod_root();
        assert!(!should_exclude(
            Path::new("content/example/scripts/splash.luau"),
            &root,
            EntryExt::Js
        ));
    }
}
