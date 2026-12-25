use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{find_fresh, parse_dep_file};

/// A checkout with one built binary, `tool`, and a test executable placed where
/// Cargo puts one. Every input is a minute older than the binary.
struct Built {
    // Held for its removal on drop.
    _root: tempfile::TempDir,
    checkout: PathBuf,
    profile: PathBuf,
}

const SOURCES: &[&str] = &["crates/tool/src/main.rs", "crates/base/src/lib.rs"];

impl Built {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("a temp dir");
        let checkout = root.path().join("check out");
        let built = Self {
            profile: checkout.join("target/debug"),
            checkout,
            _root: root,
        };
        for input in [
            "Cargo.toml",
            "Cargo.lock",
            ".cargo/config.toml",
            "rust-toolchain.toml",
            "crates/tool/Cargo.toml",
            "crates/base/Cargo.toml",
        ]
        .iter()
        .chain(SOURCES)
        {
            built.write(input, -60);
        }
        built.write_at(&built.binary(), 0);
        built.list(&sources_in(&built.checkout));
        built
    }

    fn binary(&self) -> PathBuf {
        self.profile
            .join(format!("tool{}", std::env::consts::EXE_SUFFIX))
    }

    /// Writes the dep file as Cargo does.
    fn list(&self, sources: &[PathBuf]) {
        let escape = |path: &Path| path.to_str().unwrap().replace(' ', "\\ ");
        let sources: String = sources
            .iter()
            .map(|source| format!(" {}", escape(source)))
            .collect();
        let rule = format!("{}:{sources}\n", escape(&self.binary()));
        fs::write(self.profile.join("tool.d"), rule).unwrap();
    }

    fn write(&self, relative: &str, seconds: i64) {
        self.write_at(&self.checkout.join(relative), seconds);
    }

    /// Writes `path`, dated `seconds` after the binary.
    fn write_at(&self, path: &Path, seconds: i64) {
        let binary_date = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        let offset = Duration::from_secs(seconds.unsigned_abs());
        let date = if seconds < 0 {
            binary_date - offset
        } else {
            binary_date + offset
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::create(path).unwrap().set_modified(date).unwrap();
    }

    fn find(&self, profile: &str) -> Result<PathBuf, String> {
        self.find_from(&self.profile.join("build/user/0123/out/user-0123"), profile)
    }

    fn find_from(&self, test: &Path, profile: &str) -> Result<PathBuf, String> {
        find_fresh(test, "tool", profile, &self.checkout)
    }
}

/// [`SOURCES`] as absolute paths in the checkout at `root`.
fn sources_in(root: &Path) -> Vec<PathBuf> {
    SOURCES.iter().map(|source| root.join(source)).collect()
}

#[test]
fn up_to_date_binary_is_found_from_either_test_executable_layout() {
    let built = Built::new();
    assert_eq!(built.find("debug"), Ok(built.binary()));
    let older_layout = built.profile.join("deps/user-0123");
    assert_eq!(built.find_from(&older_layout, "debug"), Ok(built.binary()));
}

#[test]
fn binary_of_another_profile_is_refused() {
    let built = Built::new();
    assert!(
        built
            .find("release")
            .unwrap_err()
            .contains("another profile")
    );
}

#[test]
fn binary_without_a_readable_dep_file_is_refused() {
    let built = Built::new();
    let dep_file = built.profile.join("tool.d");
    for text in ["", "tool:\n", "a: b\nc: d\n"] {
        fs::write(&dep_file, text).unwrap();
        assert!(built.find("debug").is_err(), "{text:?}");
    }
    fs::remove_file(&dep_file).unwrap();
    assert!(built.find("debug").is_err());
}

#[test]
fn any_input_newer_than_the_binary_is_refused() {
    for input in [
        "Cargo.toml",
        "Cargo.lock",
        ".cargo/config.toml",
        "rust-toolchain.toml",
        "crates/tool/Cargo.toml",
        "crates/base/Cargo.toml",
        "crates/base/src/lib.rs",
    ] {
        let built = Built::new();
        built.write(input, 1);
        let reason = built.find("debug").expect_err(input);
        assert!(reason.ends_with("is newer"), "{input}: {reason}");
    }
}

#[test]
fn input_as_old_as_the_binary_is_accepted() {
    let built = Built::new();
    built.write("crates/base/src/lib.rs", 0);
    assert_eq!(built.find("debug"), Ok(built.binary()));
}

/// Cargo does not rebuild a binary for the manifest of a crate it never
/// compiles, so such an edit would otherwise refuse the binary for good.
#[test]
fn manifest_of_a_crate_with_no_listed_source_is_ignored() {
    let built = Built::new();
    built.write("crates/unrelated/Cargo.toml", 1);
    assert_eq!(built.find("debug"), Ok(built.binary()));
}

#[test]
fn missing_source_or_lockfile_is_refused() {
    for input in ["crates/base/src/lib.rs", "Cargo.lock"] {
        let built = Built::new();
        fs::remove_file(built.checkout.join(input)).unwrap();
        assert!(built.find("debug").is_err(), "{input}");
    }
}

#[test]
fn binary_built_from_another_checkout_is_refused() {
    let built = Built::new();
    let beside = Built::new();
    built.list(&sources_in(&beside.checkout));
    assert!(
        built
            .find("debug")
            .unwrap_err()
            .contains("outside this checkout")
    );

    let nested = "worktrees/other";
    built.write(&format!("{nested}/Cargo.lock"), -60);
    for source in SOURCES {
        built.write(&format!("{nested}/{source}"), -60);
    }
    built.list(&sources_in(&built.checkout.join(nested)));
    assert!(
        built
            .find("debug")
            .unwrap_err()
            .contains("another checkout")
    );
}

#[test]
fn source_reached_through_a_parent_step_is_placed_by_its_real_folder() {
    let built = Built::new();
    let through = |step: &str| vec![built.checkout.join("crates/tool/src").join(step)];
    built.list(&through("../../base/src/lib.rs"));
    assert_eq!(built.find("debug"), Ok(built.binary()));

    built.list(&through("../../../../elsewhere.rs"));
    assert!(
        built
            .find("debug")
            .unwrap_err()
            .contains("outside this checkout")
    );
}

#[test]
fn dep_file_parser_unescapes_spaces_and_keeps_windows_paths() {
    let expected = |paths: &[&str]| Some(paths.iter().map(PathBuf::from).collect::<Vec<_>>());

    assert_eq!(
        parse_dep_file("/w/target/debug/tool: /w/a.rs /w/my\\ dir/b.rs\n"),
        expected(&["/w/a.rs", "/w/my dir/b.rs"])
    );
    assert_eq!(
        parse_dep_file(
            "C:\\my\\ w\\target\\debug\\tool.exe: C:\\my\\ w\\a.rs C:\\w\\src\\b.rs\r\n"
        ),
        expected(&["C:\\my w\\a.rs", "C:\\w\\src\\b.rs"])
    );
    assert_eq!(parse_dep_file("C:\\w\\tool.exe:\n"), None);
}
