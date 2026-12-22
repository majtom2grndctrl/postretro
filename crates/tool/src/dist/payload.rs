//! Payload tree assembly, completion tracking, and verification.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use super::remove::{
    LEFTOVER_ADVICE, aside_prefix, remove_tree, set_existing_payload_aside_with, unused_aside_path,
};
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
        if let Some(warning) = set_existing_payload_aside_with(payload_root, &aside, remove_tree)? {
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
                warnings.push(format!(
                    "warning: stage 5: {} is a previous payload an earlier run moved aside, and \
                     it still cannot be removed: {error}. {LEFTOVER_ADVICE}",
                    entry.path().display()
                ));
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
        || matches!(file_name(path), Some(".gitignore" | ".gitkeep"))
        || is_junk_name(file_name(path).unwrap_or_default())
        || is_build_scratch(file_name(path).unwrap_or_default())
        || matches!(
            extension(path),
            Some("map" | "ts" | "md" | "prl" | "js" | "bsp")
        )
    {
        return true;
    }

    // Any other Luau file may be a module a shipped script requires, and the
    // engine reads those from the mod root at run time. An embedded level script
    // ships beside them unread: telling the two apart would take a `require` scan
    // that computed paths defeat.
    emitted == EntryExt::Js
        && path.strip_prefix(mod_root) == Ok(Path::new(EntryExt::Luau.file_name()))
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
        || is_junk_name(file_name(path).unwrap_or_default())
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

/// Whether `name` is never source, whatever tree it turns up in: interpreter
/// and package-manager output, OS folder metadata, and editor or merge
/// backups. The one junk rule for every distribution: each copy filter skips
/// these names and each sweep refuses them, so a second copy path cannot ship
/// them.
pub(crate) fn is_junk_name(name: &str) -> bool {
    matches!(
        name,
        ".DS_Store" | "Thumbs.db" | "__pycache__" | "node_modules" | ".venv"
    ) || name.ends_with('~')
        || name.ends_with(".rs.bk")
        || matches!(
            Path::new(name).extension().and_then(OsStr::to_str),
            Some("pyc" | "orig" | "swp")
        )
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

    use super::{
        EntryExt, MARKER_NAME, Resolved, copy_prm_tree, is_build_scratch, is_pack_lock,
        remove_pack_locks, replace_payload_root, should_exclude, sweep_payload, write_marker,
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

    /// The sweep refuses the junk names the copy filter skips, so a copy path
    /// that bypasses the filter cannot ship them.
    #[test]
    fn the_sweep_refuses_a_payload_that_carries_junk() {
        for junk in [".DS_Store", "node_modules"] {
            let root = unique_temp_dir();
            let resolved = swept_payload(&root);
            fs::write(root.join(PAYLOAD_MOD_ROOT).join("maps").join(junk), "junk").unwrap();
            let error = sweep_payload(&root, Path::new(PAYLOAD_MOD_ROOT), EntryExt::Js, &resolved)
                .expect_err("junk in the payload is a forbidden artifact");
            assert!(error.contains(junk), "{error}");
            remove_temp_dir(&root);
        }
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
        for name in [
            ".build-caches",
            ".gitignore",
            ".gitkeep",
            ".DS_Store",
            "Thumbs.db",
            "node_modules",
            "notes.txt~",
        ] {
            assert!(
                should_exclude(&root.join(name), &root, EntryExt::Js),
                "{name}"
            );
        }
    }

    /// Only the entry script is language-dependent. Any other Luau file may be a
    /// module a shipped script requires at run time.
    #[test]
    fn should_exclude_drops_no_luau_but_a_start_script_the_entry_replaces() {
        let root = mod_root();
        let entry = root.join("start-script.luau");
        assert!(should_exclude(&entry, &root, EntryExt::Js));
        assert!(!should_exclude(&entry, &root, EntryExt::Luau));
        for module in [
            "helpers.luau",
            "scripts/level.luau",
            "scripts/start-script.luau",
        ] {
            for emitted in [EntryExt::Js, EntryExt::Luau] {
                assert!(
                    !should_exclude(&root.join(module), &root, emitted),
                    "{module} with {emitted:?}"
                );
            }
        }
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

    /// The whole replace on a real tree: the old payload goes, a leftover an
    /// earlier run left under any `.deleting-` name is collected, and the new
    /// root starts with nothing in it but the marker.
    #[test]
    fn replacing_a_payload_collects_an_earlier_runs_leftover() {
        let root = unique_temp_dir();
        let payload_root = root.join("postretro-dev");
        fs::create_dir_all(payload_root.join("core")).expect("old payload created");
        fs::write(payload_root.join("core").join("old.txt"), "old").expect("file written");
        for leftover in [".postretro-dev.deleting-1", ".postretro-dev.deleting-1-2"] {
            let nested = root.join(leftover).join("tools").join("target");
            fs::create_dir_all(&nested).expect("leftover created");
            fs::write(nested.join("stuck.rlib"), "stuck").expect("file written");
        }

        replace_payload_root(&root, &payload_root, "postretro-dev", &[])
            .expect("the payload root is replaced");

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

    /// A leftover that cannot be removed never fails the run that finds it, and
    /// the warning says an earlier run set it aside, not this one. A directory
    /// its owner cannot write is such a leftover; root ignores the permission,
    /// so there is nothing to observe when the removal succeeds.
    #[cfg(unix)]
    #[test]
    fn a_leftover_that_still_cannot_be_removed_warns_and_the_run_goes_on() {
        use std::os::unix::fs::PermissionsExt;

        let root = unique_temp_dir();
        let payload_root = root.join("postretro-dev");
        let leftover = root.join(".postretro-dev.deleting-1");
        let locked = leftover.join("locked");
        fs::create_dir_all(&locked).expect("leftover created");
        fs::write(locked.join("stuck"), "stuck").expect("file written");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))
            .expect("directory made read-only");

        let warnings = super::clear_stale_stage_five_siblings(&root, "postretro-dev")
            .expect("a stuck leftover is not an error");
        if leftover.exists() {
            assert_eq!(warnings.len(), 1, "{warnings:?}");
            assert!(warnings[0].starts_with("warning:"), "{}", warnings[0]);
            assert!(warnings[0].contains("an earlier run"), "{}", warnings[0]);
            assert!(
                warnings[0].contains(&leftover.display().to_string()),
                "{}",
                warnings[0]
            );
            replace_payload_root(&root, &payload_root, "postretro-dev", &[])
                .expect("the run goes on past the leftover");
            assert!(payload_root.join(MARKER_NAME).is_file());
        }
        let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o755));
        remove_temp_dir(&root);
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
