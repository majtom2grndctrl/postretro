//! Removal and replacement of the trees a distribution run sets aside, leaves
//! behind, or uses as scratch.
//!
//! A previous payload is renamed aside to `.<package>.deleting-<id>` and then
//! deleted, so the payload root never holds old and new files together. A
//! recursive delete can fail although nothing is wrong with the tree: with
//! "directory not empty", or, on Windows, with a denial while another program
//! briefly holds a handle inside it. One more pass has been enough to clear
//! either, so the pass repeats a bounded number of times with a short backoff.
//! A denial on any other platform is the tree's own permissions, which no pass
//! changes, so it is reported at once. Nothing here changes a permission: a
//! tree that cannot be removed as it stands is reported.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging (§Completion gate)

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How many removal passes run before the failure is reported, and the base
/// delay between passes (it grows linearly with the pass number).
pub(super) const REMOVE_TREE_ATTEMPTS: u32 = 5;
const REMOVE_TREE_BACKOFF: Duration = Duration::from_millis(100);

/// Whether an error looks like a program holding a handle inside a directory.
///
/// Only Windows reports a held handle as a denial. `PermissionDenied` is the
/// kind it maps to; the two raw codes that carry it — `ERROR_ACCESS_DENIED`
/// (5, how a held descendant handle surfaces) and `ERROR_SHARING_VIOLATION`
/// (32) — are matched directly so a future `ErrorKind` remapping cannot quietly
/// drop them. Elsewhere a denial is a permission no retry changes, and those
/// raw codes are other errors (`EIO`, `EPIPE` on Unix).
fn is_lock_denial(error: &io::Error) -> bool {
    cfg!(windows)
        && (error.kind() == io::ErrorKind::PermissionDenied
            || matches!(error.raw_os_error(), Some(5) | Some(32)))
}

/// The one definition of a removal failure worth another pass.
fn is_transient(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::DirectoryNotEmpty || is_lock_denial(error)
}

/// Remove a directory tree, repeating the pass past a transient failure.
///
/// A tree that is already gone is a success: the goal is its absence. Success
/// is never reported while the path still exists.
pub(super) fn remove_tree(path: &Path) -> io::Result<()> {
    remove_tree_with(path, |path| fs::remove_dir_all(path), std::thread::sleep)
}

pub(super) fn remove_tree_with<Remove, Sleep>(
    path: &Path,
    mut remove: Remove,
    mut sleep: Sleep,
) -> io::Result<()>
where
    Remove: FnMut(&Path) -> io::Result<()>,
    Sleep: FnMut(Duration),
{
    let mut attempt = 1;
    loop {
        let error = match remove(path) {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        // "Not found" can come from an entry inside the tree that vanished
        // mid-pass, so it proves nothing about the root: look.
        let vanished = error.kind() == io::ErrorKind::NotFound;
        if vanished && is_absent(path) {
            return Ok(());
        }
        if (vanished || is_transient(&error)) && attempt < REMOVE_TREE_ATTEMPTS {
            sleep(REMOVE_TREE_BACKOFF * attempt);
            attempt += 1;
        } else {
            return Err(error);
        }
    }
}

fn is_absent(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// Clear a run's stage-2 scratch directory so the stage can refill it.
///
/// A scratch tree that will not go is usually held open, so the failure
/// says what to close.
pub(crate) fn clear_scratch(scratch: &Path) -> Result<(), String> {
    remove_tree(scratch).map_err(|error| {
        format!(
            "stage 2: clear scratch {}: {error}. A program may be holding something open inside \
             it — commonly a file-browser window, a shell whose current directory is under it, \
             or a tool still running from it. Close whatever is browsing or running under it and \
             re-run, or delete the folder by hand.",
            scratch.display()
        )
    })
}

/// The prefix every set-aside payload's name starts with.
pub(super) fn aside_prefix(package_name: &str) -> String {
    format!(".{package_name}.deleting-")
}

/// A set-aside name nothing holds yet: the prefix and this process's id, plus
/// a counter when a leftover stage 5's sweep could not remove already holds
/// that name — a rename onto it would fail.
pub(super) fn unused_aside_path(output_root: &Path, package_name: &str) -> PathBuf {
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
/// A failed delete leaves the partial tree under its `.deleting-` name. A
/// leftover is identified by that name alone and carries no completion marker.
pub(super) fn set_existing_payload_aside_with<RemoveTree>(
    payload_root: &Path,
    aside: &Path,
    remove_tree: RemoveTree,
) -> Result<Option<String>, String>
where
    RemoveTree: FnOnce(&Path) -> io::Result<()>,
{
    rename_aside(payload_root, aside)?;

    Ok(remove_tree(aside).err().map(|error| {
        format!(
            "warning: stage 5: the previous payload was moved aside to {} but could not be \
             fully removed: {error}. {LEFTOVER_ADVICE}",
            aside.display()
        )
    }))
}

/// What every leftover warning tells its reader to do about it.
pub(super) const LEFTOVER_ADVICE: &str = "This run's payload is not affected. The leftover is not a payload \
     — do not send it. The next run removes it, or delete it by hand.";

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

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::super::payload::MARKER_NAME;
    use super::{
        REMOVE_TREE_ATTEMPTS, remove_tree, remove_tree_with, rename_aside_with,
        set_existing_payload_aside_with, unused_aside_path,
    };

    fn unique_temp_dir() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time follows Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "postretro_dist_remove_{}_{}_{}",
            std::process::id(),
            unique,
            sequence
        ));
        fs::create_dir_all(&path).expect("temporary tree created");
        path
    }

    /// The failure this module exists for: the pass empties what it listed and
    /// the directory's own removal still reports "directory not empty". The
    /// first pass here ends that way on a real tree; the plain
    /// `fs::remove_dir_all` it stands for would stop there.
    #[test]
    fn a_directory_not_empty_failure_is_cleared_by_the_next_pass() {
        let root = unique_temp_dir();
        let tree = root.join("aside");
        let deps = tree.join("target").join("debug").join("deps");
        fs::create_dir_all(&deps).expect("tree created");
        fs::write(deps.join("first.rlib"), "first").expect("file written");
        fs::write(deps.join("second.rlib"), "second").expect("file written");

        let passes = Cell::new(0u32);
        let sleeps = Cell::new(0u32);
        let result = remove_tree_with(
            &tree,
            |path| {
                passes.set(passes.get() + 1);
                if passes.get() > 1 {
                    return fs::remove_dir_all(path);
                }
                fs::remove_file(deps.join("first.rlib"))?;
                fs::remove_dir(&deps)
            },
            |_: Duration| sleeps.set(sleeps.get() + 1),
        );

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(passes.get(), 2, "one failed pass, one clean pass");
        assert_eq!(sleeps.get(), 1, "one backoff before the retry");
        assert!(!tree.exists(), "the whole tree is gone");
        let _ = fs::remove_dir_all(&root);
    }

    /// On Windows a handle another program briefly holds inside the tree
    /// surfaces as a denial. It is transient in the same sense, so it takes the
    /// same retry.
    #[cfg(windows)]
    #[test]
    fn a_lock_denial_is_retried_with_backoff_then_succeeds() {
        for denial in [
            io::Error::from_raw_os_error(32),
            io::Error::from_raw_os_error(5),
            io::Error::from(io::ErrorKind::PermissionDenied),
        ] {
            let denial = Cell::new(Some(denial));
            let passes = Cell::new(0u32);
            let sleeps = Cell::new(0u32);
            let result = remove_tree_with(
                Path::new("scratch"),
                |_| {
                    passes.set(passes.get() + 1);
                    denial.take().map_or(Ok(()), Err)
                },
                |_: Duration| sleeps.set(sleeps.get() + 1),
            );

            assert!(result.is_ok(), "{result:?}");
            assert_eq!(passes.get(), 2);
            assert_eq!(sleeps.get(), 1);
        }
    }

    /// Off Windows a denial is the tree's own permissions, which no pass
    /// changes, and the raw codes Windows uses for a held handle are other
    /// errors. Each is reported at once rather than costing a backoff.
    #[cfg(not(windows))]
    #[test]
    fn a_denial_off_windows_is_reported_at_once() {
        for denial in [
            io::Error::from(io::ErrorKind::PermissionDenied),
            io::Error::from_raw_os_error(5),
            io::Error::from_raw_os_error(32),
        ] {
            let denial = Cell::new(Some(denial));
            let passes = Cell::new(0u32);
            let result = remove_tree_with(
                Path::new("scratch"),
                |_| {
                    passes.set(passes.get() + 1);
                    denial.take().map_or(Ok(()), Err)
                },
                |_: Duration| panic!("a denial off Windows must not sleep or retry"),
            );

            assert!(result.is_err());
            assert_eq!(passes.get(), 1);
        }
    }

    /// The passes are bounded and the last error is the one reported.
    #[test]
    fn a_failure_that_never_clears_is_reported_after_a_bounded_number_of_passes() {
        let passes = Cell::new(0u32);
        let result = remove_tree_with(
            Path::new("aside"),
            |_| {
                passes.set(passes.get() + 1);
                Err(io::Error::from(io::ErrorKind::DirectoryNotEmpty))
            },
            |_: Duration| {},
        );

        let error = result.expect_err("a tree that never empties fails");
        assert_eq!(error.kind(), io::ErrorKind::DirectoryNotEmpty);
        assert_eq!(passes.get(), REMOVE_TREE_ATTEMPTS);
    }

    /// The retry is scoped to the failures a second pass can cure.
    #[test]
    fn an_unrelated_error_is_reported_at_once() {
        let passes = Cell::new(0u32);
        let result = remove_tree_with(
            Path::new("aside"),
            |_| {
                passes.set(passes.get() + 1);
                Err(io::Error::from(io::ErrorKind::InvalidInput))
            },
            |_: Duration| panic!("an unrelated error must not sleep or retry"),
        );

        assert!(result.is_err());
        assert_eq!(passes.get(), 1);
    }

    #[test]
    fn a_tree_that_is_already_gone_is_a_success() {
        let root = unique_temp_dir();
        assert!(remove_tree(&root.join("never-created")).is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    /// "Not found" from a pass says an entry vanished, not that the tree did.
    /// While the root still exists the removal goes again, and success is
    /// reported only once it is gone.
    #[test]
    fn not_found_is_a_success_only_once_the_tree_itself_is_gone() {
        let root = unique_temp_dir();
        let tree = root.join("aside");
        fs::create_dir_all(tree.join("kept")).expect("tree created");

        let passes = Cell::new(0u32);
        let result = remove_tree_with(
            &tree,
            |path| {
                passes.set(passes.get() + 1);
                if passes.get() > 1 {
                    return fs::remove_dir_all(path);
                }
                Err(io::Error::from(io::ErrorKind::NotFound))
            },
            |_: Duration| {},
        );
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(passes.get(), 2, "the tree still existed, so it went again");
        assert!(!tree.exists());

        fs::create_dir_all(&tree).expect("tree created");
        let result = remove_tree_with(
            &tree,
            |_| Err(io::Error::from(io::ErrorKind::NotFound)),
            |_: Duration| {},
        );
        assert_eq!(
            result.expect_err("the tree is still there").kind(),
            io::ErrorKind::NotFound
        );
        assert!(tree.exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// Nothing here repairs a tree's permissions. A directory its owner cannot
    /// write is reported, and is left exactly as it was found. Root ignores the
    /// permission, so there is nothing to observe when the removal succeeds.
    #[cfg(unix)]
    #[test]
    fn a_read_only_directory_is_reported_and_its_permissions_are_left_alone() {
        use std::os::unix::fs::PermissionsExt;

        let root = unique_temp_dir();
        let tree = root.join("aside");
        let locked = tree.join("locked");
        fs::create_dir_all(&locked).expect("tree created");
        fs::write(locked.join("file"), "kept").expect("file written");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))
            .expect("directory made read-only");

        let result = remove_tree_with(&tree, |path| fs::remove_dir_all(path), |_: Duration| {});

        if let Err(error) = result {
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            let mode = fs::metadata(&locked)
                .expect("directory still there")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o555, "permissions untouched");
            assert!(locked.join("file").is_file());
        }
        let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o755));
        let _ = fs::remove_dir_all(&root);
    }

    /// Once the old payload is aside, the payload root is free for the run that
    /// is about to fill it. A delete that fails must not fail that run or put
    /// the partial tree back: it warns, naming the leftover, which stays under
    /// its `.deleting-` name and carries no completion marker.
    #[test]
    fn a_failed_delete_of_the_old_payload_warns_and_leaves_the_partial_tree_aside() {
        let root = unique_temp_dir();
        let payload_root = root.join("postretro-dev");
        let aside = root.join(".postretro-dev.deleting-test");
        fs::create_dir_all(&payload_root).expect("payload root created");
        fs::write(payload_root.join("retained.txt"), "retained")
            .expect("retained payload file written");
        fs::write(payload_root.join("removed.txt"), "removed")
            .expect("removed payload file written");

        let result = set_existing_payload_aside_with(&payload_root, &aside, |partial| {
            fs::remove_file(partial.join("removed.txt"))?;
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "simulated partial removal",
            ))
        });

        let warning = result
            .expect("a failed cleanup does not fail the run")
            .expect("a failed cleanup is reported");
        assert!(warning.starts_with("warning:"), "{warning}");
        assert!(warning.contains(&aside.display().to_string()), "{warning}");
        assert!(warning.contains("simulated partial removal"), "{warning}");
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
        let _ = fs::remove_dir_all(&root);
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
        let _ = fs::remove_dir_all(&root);
    }

    /// Antivirus and the search indexer take brief handles on freshly written
    /// files, so the move-aside must survive a denial that clears on its own
    /// rather than failing the whole distribution on the first one.
    #[cfg(windows)]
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
    #[cfg(windows)]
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
}
