//! Removal of a tree a distribution run has set aside, left behind, or uses as
//! scratch.
//!
//! A recursive delete can fail although nothing is wrong with the tree: with
//! "directory not empty", or, on Windows, with a denial while another program
//! briefly holds a handle inside it. One more pass has been enough to clear
//! either, so the pass repeats a bounded number of times with a short backoff.
//! Nothing here changes a permission: a tree that cannot be removed as it
//! stands is reported.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging (§Completion gate)

use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

/// How many removal passes run before the failure is reported, and the base
/// delay between passes (it grows linearly with the pass number).
pub(super) const REMOVE_TREE_ATTEMPTS: u32 = 5;
const REMOVE_TREE_BACKOFF: Duration = Duration::from_millis(100);

/// Whether an error looks like a program holding a handle inside a directory.
///
/// `PermissionDenied` is the portable signal; on Windows the two raw codes that
/// carry this — `ERROR_ACCESS_DENIED` (5, how a held descendant handle surfaces)
/// and `ERROR_SHARING_VIOLATION` (32) — are matched directly so a future
/// `ErrorKind` remapping cannot quietly drop them.
pub(super) fn is_lock_denial(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
        || matches!(error.raw_os_error(), Some(5) | Some(32))
}

/// The one definition of a removal failure worth another pass.
fn is_transient(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::DirectoryNotEmpty || is_lock_denial(error)
}

/// Remove a directory tree, repeating the pass past a transient failure.
///
/// A tree that is already gone is a success: the goal is its absence. Success
/// is never reported while the path still exists.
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

    /// A handle another program briefly holds inside the tree surfaces as a
    /// denial. It is transient in the same sense, so it takes the same retry.
    #[test]
    fn a_lock_denial_is_retried_with_backoff_then_succeeds() {
        for denial in [
            io::Error::from_raw_os_error(32),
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
}
