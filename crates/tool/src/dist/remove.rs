//! Removal of a tree a distribution run has set aside or left behind.
//!
//! `fs::remove_dir_all` lists a directory, unlinks what it listed, then removes
//! the directory. Anything that enters the directory after the listing — or that
//! the listing missed — fails that last step with "directory not empty" and
//! leaves the rest of the tree behind. One more pass clears it, so the pass is
//! repeated a bounded number of times.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging (§Completion gate)

use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

/// How many removal passes run before a tree that keeps refilling is reported,
/// and the base delay between passes (it grows linearly with the pass number).
pub(super) const REMOVE_TREE_ATTEMPTS: u32 = 5;
const REMOVE_TREE_BACKOFF: Duration = Duration::from_millis(100);

/// Remove a directory tree, riding out the two failures a second pass cures.
///
/// A tree that is already gone is a success: the goal is its absence.
pub(crate) fn remove_tree(path: &Path) -> io::Result<()> {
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
    let mut made_writable = false;
    loop {
        match remove(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error)
                if error.kind() == io::ErrorKind::DirectoryNotEmpty
                    && attempt < REMOVE_TREE_ATTEMPTS =>
            {
                sleep(REMOVE_TREE_BACKOFF * attempt);
                attempt += 1;
            }
            // A directory its owner cannot write refuses to give up its entries.
            // The tree is being deleted, so its permissions are not worth
            // keeping: grant the access once and go again.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && !made_writable => {
                made_writable = true;
                make_tree_writable(path);
            }
            Err(error) => return Err(error),
        }
    }
}

/// Best effort: whatever this cannot change, the removal that follows reports.
/// Symlinks are neither followed nor touched.
fn make_tree_writable(path: &Path) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    if metadata.file_type().is_symlink() {
        return;
    }
    grant_owner_access(path, &metadata);
    if !metadata.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        make_tree_writable(&entry.path());
    }
}

/// Unlinking needs write and search access on the *directory*; a read-only file
/// inside a writable directory already deletes.
#[cfg(unix)]
fn grant_owner_access(path: &Path, metadata: &fs::Metadata) {
    use std::os::unix::fs::PermissionsExt;

    const OWNER_ALL: u32 = 0o700;
    if !metadata.is_dir() {
        return;
    }
    let mode = metadata.permissions().mode();
    if mode & OWNER_ALL != OWNER_ALL {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode | OWNER_ALL));
    }
}

/// Windows refuses to delete an entry carrying the read-only attribute, so the
/// attribute is cleared on files and directories alike.
#[cfg(not(unix))]
#[allow(
    clippy::permissions_set_readonly_false,
    reason = "off Unix this clears the read-only attribute and grants nothing else"
)]
fn grant_owner_access(path: &Path, metadata: &fs::Metadata) {
    let mut permissions = metadata.permissions();
    if permissions.readonly() {
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{REMOVE_TREE_ATTEMPTS, remove_tree, remove_tree_with};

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

    /// The observed failure: a file enters a directory after the removal pass
    /// listed it, so the directory's own removal reports it is not empty. The
    /// first pass here is a real one that loses that race; the plain
    /// `fs::remove_dir_all` it stands for would stop there.
    #[test]
    fn a_file_that_arrives_during_removal_is_cleared_by_the_next_pass() {
        let root = unique_temp_dir();
        let tree = root.join("aside");
        let deps = tree.join("target").join("debug").join("deps");
        fs::create_dir_all(&deps).expect("tree created");
        fs::write(deps.join("early.rlib"), "early").expect("file written");

        let passes = Cell::new(0u32);
        let sleeps = Cell::new(0u32);
        let result = remove_tree_with(
            &tree,
            |path| {
                passes.set(passes.get() + 1);
                if passes.get() > 1 {
                    return fs::remove_dir_all(path);
                }
                // What a pass that lost the race does: unlink everything it
                // listed, then fail to remove the directory holding a late file.
                fs::remove_file(deps.join("early.rlib"))?;
                fs::write(deps.join("late.rlib"), "late")?;
                fs::remove_dir(&deps)
            },
            |_: Duration| sleeps.set(sleeps.get() + 1),
        );

        assert!(result.is_ok(), "{result:?}");
        assert_eq!(passes.get(), 2, "one losing pass, one clean pass");
        assert_eq!(sleeps.get(), 1, "one backoff before the retry");
        assert!(!tree.exists(), "the whole tree is gone");
        let _ = fs::remove_dir_all(&root);
    }

    /// A tree that refills on every pass is something still writing into it.
    /// The passes are bounded and the last error is the one reported.
    #[test]
    fn a_tree_that_keeps_refilling_is_reported_after_a_bounded_number_of_passes() {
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

    /// A directory its owner cannot write keeps its entries, so the plain
    /// recursive removal fails on it. Root ignores the permission, so the
    /// control assertion is skipped when the plain removal succeeds.
    #[cfg(unix)]
    #[test]
    fn a_read_only_nested_directory_does_not_stop_the_removal() {
        use std::os::unix::fs::PermissionsExt;

        let root = unique_temp_dir();
        let tree = root.join("aside");
        let locked = tree.join("tools").join("locked");
        fs::create_dir_all(locked.join("inner")).expect("tree created");
        fs::write(locked.join("inner").join("file"), "kept").expect("file written");
        fs::write(locked.join("file"), "kept").expect("file written");
        for directory in [locked.join("inner"), locked.clone()] {
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o555))
                .expect("directory made read-only");
        }
        if fs::remove_dir_all(&tree).is_ok() {
            // Running as root: the permission is not enforced, nothing to prove.
            let _ = fs::remove_dir_all(&root);
            return;
        }
        assert!(locked.join("file").is_file(), "the plain removal left it");

        let result = remove_tree(&tree);
        assert!(result.is_ok(), "{result:?}");
        assert!(!tree.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
