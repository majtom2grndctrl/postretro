//! The one copy every engine-owned tree takes into an SDK bundle, and the rule
//! for what it leaves behind.
//!
//! A bundle is the install's working tree minus build output, junk, and what
//! git ignores. Whatever else is there ships: a tracked file as it is on disk,
//! local edits included, and an untracked file that is not ignored — a
//! developer trying out an uncommitted doc or tool must see it in the bundle.
//! Two rules do the subtracting:
//!
//! - **Structural, always.** A directory tagged as a cache (`CACHEDIR.TAG`, which
//!   cargo writes into every target directory) and a short list of names that are
//!   never source. This holds wherever the install root is, a bundle or a source
//!   archive included.
//! - **The repository's ignore rules, when the install root is a git work
//!   tree.** Untracked paths matched by its `.gitignore` files or its
//!   `.git/info/exclude` are skipped, so a new ignore rule needs no mirror
//!   here. The builder's global excludes file is not consulted: what ships must
//!   not depend on whose machine built it. Git is consulted, never required: no
//!   work tree or no `git` means the structural rule alone, with a note saying
//!   why.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging (§SDK bundle)

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::dist::payload::{is_build_scratch, is_junk_name};

/// The file that tags a directory as a cache, and the signature its content
/// must start with (the Cache Directory Tagging Specification). Cargo writes
/// one into every target directory.
const CACHE_TAG_NAME: &str = "CACHEDIR.TAG";
pub(super) const CACHE_TAG_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

/// What the copy leaves out beyond the fixed name rules: the untracked paths
/// the repository ignores under the install root, when git can say.
#[derive(Debug, Default)]
pub(super) struct BundleFilter {
    git_ignored: BTreeSet<PathBuf>,
}

impl BundleFilter {
    /// Build the filter for the engine-owned `trees` under `install_root`.
    ///
    /// Git is asked only when the install root is itself the top of a work
    /// tree. An install that merely sits inside one — a bundle under a
    /// checkout's ignored `dist/` — would have every file reported ignored.
    pub(super) fn for_install(install_root: &Path, trees: &[&str]) -> Self {
        if !install_root.join(".git").exists() {
            println!(
                "  the install root is not the top of a git work tree; excluding caches and \
                 junk by name only"
            );
            return Self::default();
        }
        Self::from_listing(install_root, ignored_listing_command(install_root, trees))
    }

    /// Run `command`, which lists ignored paths relative to `install_root`.
    /// Separate from [`Self::for_install`] so a test can pin the environment
    /// git runs in.
    fn from_listing(install_root: &Path, command: Command) -> Self {
        match git_ignored_paths(install_root, command) {
            Ok(git_ignored) => {
                println!(
                    "  excluding {} git-ignored entries under the install's engine-owned trees \
                     (an ignored directory is one entry)",
                    git_ignored.len()
                );
                Self { git_ignored }
            }
            Err(reason) => {
                println!(
                    "  git's ignore rules were not applied ({reason}); excluding caches and junk \
                     by name only"
                );
                Self::default()
            }
        }
    }

    /// Whether `source_path`, an entry named `name` inside a directory named
    /// `parent_name`, must not enter the bundle. This is the single decision
    /// point for every engine-owned tree and the starter.
    fn skips(
        &self,
        source_path: &Path,
        name: &str,
        parent_name: Option<&str>,
        is_dir: bool,
        skip_stale_outputs: bool,
    ) -> bool {
        should_skip_bundle_entry(name, parent_name, skip_stale_outputs)
            || self.git_ignored.contains(source_path)
            || (is_dir && is_tagged_cache_dir(source_path))
    }
}

/// The git command that lists untracked, ignored paths under `trees`.
///
/// `--exclude-standard` reads the repository's `.gitignore` files, its
/// `.git/info/exclude`, and the user's global excludes file. The first two are
/// rules someone gave this repository; the third belongs to the machine, so it
/// is emptied. Precomposition is switched off so git reports each name in the
/// byte form the directory holds — the form `read_dir` returns and the copy
/// compares against. With it on, macOS git recomposes accented names.
fn ignored_listing_command(install_root: &Path, trees: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(install_root)
        .args([
            "-c",
            "core.excludesFile=",
            "-c",
            "core.precomposeUnicode=false",
        ])
        .args([
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
            "--",
        ])
        .args(trees)
        // A caller's repository overrides would answer for some other tree.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

/// The paths `command` lists, joined onto `install_root`, or why there are none
/// to trust.
///
/// Git separates components with `/`. Each is pushed onto `install_root` on its
/// own, so the result matches the path `read_dir` builds even under a Windows
/// verbatim (`\\?\`) root, where `/` is not a separator.
fn git_ignored_paths(
    install_root: &Path,
    mut command: Command,
) -> Result<BTreeSet<PathBuf>, String> {
    let output = command
        .output()
        .map_err(|error| format!("git could not be run: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "git {}: {}",
            output.status,
            stderr.lines().next().unwrap_or("no message")
        ));
    }
    let listing = String::from_utf8(output.stdout)
        .map_err(|_| "git listed an ignored path that is not valid UTF-8".to_string())?;
    Ok(listing
        .split('\0')
        .map(|path| path.trim_end_matches('/'))
        .filter(|path| !path.is_empty())
        .map(|path| {
            let mut joined = install_root.to_path_buf();
            joined.extend(path.split('/'));
            joined
        })
        .collect())
}

/// Whether `directory` carries a valid cache tag. The signature is checked, as
/// the specification requires, so a file that merely has the name tags nothing.
pub(super) fn is_tagged_cache_dir(directory: &Path) -> bool {
    let Ok(file) = fs::File::open(directory.join(CACHE_TAG_NAME)) else {
        return false;
    };
    let mut signature = Vec::with_capacity(CACHE_TAG_SIGNATURE.len());
    file.take(CACHE_TAG_SIGNATURE.len() as u64)
        .read_to_end(&mut signature)
        .is_ok_and(|_| signature == CACHE_TAG_SIGNATURE)
}

/// Copy a directory tree into the bundle, leaving out what `filter` and the
/// fixed name rules exclude. When `skip_stale_outputs` is set (the starter tree),
/// stale committed generated `.prl`/`.js` build outputs are also dropped.
pub(super) fn copy_bundle_tree(
    source: &Path,
    destination: &Path,
    filter: &BundleFilter,
    skip_stale_outputs: bool,
) -> Result<usize, String> {
    let source_parent = source.file_name().and_then(OsStr::to_str);
    copy_bundle_tree_inner(
        source,
        destination,
        filter,
        source_parent,
        skip_stale_outputs,
    )
}

fn copy_bundle_tree_inner(
    source: &Path,
    destination: &Path,
    filter: &BundleFilter,
    parent_name: Option<&str>,
    skip_stale_outputs: bool,
) -> Result<usize, String> {
    fs::create_dir_all(destination).map_err(|error| {
        format!(
            "sdk-dist stage 5: create destination tree {}: {error}",
            destination.display()
        )
    })?;
    let entries = fs::read_dir(source).map_err(|error| {
        format!(
            "sdk-dist stage 5: read source tree {}: {error}",
            source.display()
        )
    })?;

    let mut copied = 0;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("sdk-dist stage 5: read source tree entry: {error}"))?;
        let source_path = entry.path();
        let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            return Err(format!(
                "sdk-dist stage 5: source tree entry {} is not valid UTF-8",
                source_path.display()
            ));
        };
        let file_type = entry.file_type().map_err(|error| {
            format!(
                "sdk-dist stage 5: inspect source tree entry {}: {error}",
                source_path.display()
            )
        })?;
        if filter.skips(
            &source_path,
            &name,
            parent_name,
            file_type.is_dir(),
            skip_stale_outputs,
        ) {
            continue;
        }

        let destination_path = destination.join(&name);
        if file_type.is_dir() {
            copied += copy_bundle_tree_inner(
                &source_path,
                &destination_path,
                filter,
                Some(name.as_str()),
                skip_stale_outputs,
            )?;
        } else if file_type.is_file() {
            fs::copy(&source_path, &destination_path).map_err(|error| {
                format!(
                    "sdk-dist stage 5: copy {} to {}: {error}",
                    source_path.display(),
                    destination_path.display()
                )
            })?;
            copied += 1;
        } else {
            return Err(format!(
                "sdk-dist stage 5: refuse non-regular source tree entry {}",
                source_path.display()
            ));
        }
    }
    Ok(copied)
}

/// Return whether a tree entry's name alone keeps it out of the SDK bundle.
///
/// Always drops junk ([`is_junk_name`]), build caches, `maps/autosave/`, any
/// `.git*` entry, and compiler scratch a killed bake left behind. When
/// `skip_stale_outputs` is set (the starter tree), also drops committed
/// generated `.prl`/`.js`: stage 2 supplies the fresh `.js`, and the bundle
/// ships no `.prl`.
fn should_skip_bundle_entry(
    name: &str,
    parent_name: Option<&str>,
    skip_stale_outputs: bool,
) -> bool {
    if name == ".build-caches"
        || name.starts_with(".git")
        || is_junk_name(name)
        || is_build_scratch(name)
    {
        return true;
    }
    if name == "autosave" && parent_name == Some("maps") {
        return true;
    }
    if skip_stale_outputs
        && matches!(
            Path::new(name).extension().and_then(OsStr::to_str),
            Some("prl" | "js")
        )
    {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn skip_predicate_drops_caches_vcs_and_os_junk_in_both_modes() {
        for skip_stale in [false, true] {
            for name in [
                ".build-caches",
                ".DS_Store",
                ".git",
                ".gitignore",
                ".gitkeep",
                ".gitattributes",
            ] {
                assert!(
                    should_skip_bundle_entry(name, None, skip_stale),
                    "{name} (skip_stale={skip_stale})"
                );
            }
        }
    }

    #[test]
    fn skip_predicate_scopes_autosave_to_the_maps_parent() {
        assert!(should_skip_bundle_entry("autosave", Some("maps"), false));
        assert!(!should_skip_bundle_entry(
            "autosave",
            Some("scripts"),
            false
        ));
        assert!(!should_skip_bundle_entry("autosave", None, false));
    }

    #[test]
    fn skip_predicate_keeps_sources_and_assets_in_both_modes() {
        for skip_stale in [false, true] {
            for name in [
                "start-script.ts",
                "start-script.luau",
                "README.md",
                "texture.png",
                "scene.gltf",
                "data.json",
            ] {
                assert!(
                    !should_skip_bundle_entry(name, Some("maps"), skip_stale),
                    "{name} (skip_stale={skip_stale})"
                );
            }
        }
    }

    #[test]
    fn skip_predicate_drops_stale_build_outputs_only_for_the_starter_tree() {
        for name in ["arena.prl", "start-script.js"] {
            assert!(
                should_skip_bundle_entry(name, Some("maps"), true),
                "{name} dropped for the starter tree"
            );
            assert!(
                !should_skip_bundle_entry(name, Some("maps"), false),
                "{name} kept for a verbatim tree"
            );
        }
    }

    /// Compiler scratch a killed bake left behind is not a source, in either
    /// copy mode.
    #[test]
    fn skip_predicate_drops_build_scratch_in_both_modes() {
        for skip_stale in [false, true] {
            for name in [
                ".arena.prl.pack-a1B2c3.tmp",
                ".arena.prl.cluster-sh-XyZ09.spool",
                "wall_n.prm.tmp.4812",
            ] {
                assert!(
                    should_skip_bundle_entry(name, Some("maps"), skip_stale),
                    "{name} (skip_stale={skip_stale})"
                );
            }
        }
    }

    /// Junk is recognised by name wherever it sits, and nothing a tree ships
    /// on purpose is caught with it.
    #[test]
    fn junk_names_are_dropped_and_sources_are_kept() {
        for name in [
            ".DS_Store",
            "Thumbs.db",
            "__pycache__",
            "node_modules",
            ".venv",
            "gen_normal.cpython-314.pyc",
            "README.md~",
            "main.rs.bk",
            "merge.orig",
            ".notes.md.swp",
        ] {
            assert!(is_junk_name(name), "{name}");
            assert!(
                should_skip_bundle_entry(name, Some("tools"), false),
                "{name}"
            );
        }
        for name in [
            "target",
            "Cargo.lock",
            "gen_normal.py",
            "requirements.txt",
            "main.rs",
            "postretro.d.ts",
            "origin.png",
        ] {
            assert!(!is_junk_name(name), "{name}");
        }
    }

    fn unique_temp_dir() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time follows Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "postretro_sdk_copy_{}_{}_{}",
            std::process::id(),
            unique,
            sequence
        ));
        fs::create_dir_all(&path).expect("temporary tree created");
        path
    }

    fn write(root: &Path, relative: &str, contents: &[u8]) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().expect("file has a parent")).expect("parent created");
        fs::write(path, contents).expect("file written");
    }

    /// Every file under `root`, keyed by its `/`-separated relative path.
    fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
        fn walk(root: &Path, directory: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
            for entry in fs::read_dir(directory).expect("directory reads") {
                let path = entry.expect("entry reads").path();
                if path.is_dir() {
                    walk(root, &path, files);
                } else {
                    let relative = path.strip_prefix(root).expect("path is under root");
                    let key: Vec<_> = relative
                        .components()
                        .map(|component| component.as_os_str().to_string_lossy())
                        .collect();
                    files.insert(key.join("/"), fs::read(&path).expect("file reads"));
                }
            }
        }
        let mut files = BTreeMap::new();
        walk(root, root, &mut files);
        files
    }

    fn valid_cache_tag() -> Vec<u8> {
        let mut tag = CACHE_TAG_SIGNATURE.to_vec();
        tag.extend_from_slice(b"\n# This file is a cache directory tag created by cargo.\n");
        tag
    }

    /// The defect: `tools/` carried a nested cargo target directory into the
    /// bundle. The tree here holds one, plus every other excluded kind; the copy
    /// must drop exactly those and reproduce the rest byte for byte. No git is
    /// involved, so this is the rule a bundle or source archive gets.
    #[test]
    fn an_engine_owned_tree_copies_without_caches_and_junk_and_is_otherwise_identical() {
        let root = unique_temp_dir();
        let source = root.join("install").join("tools");
        let kept: [(&str, &[u8]); 9] = [
            ("README.md", b"# tools\n"),
            ("gen_normal.py", b"print('normal')\n"),
            ("tests/fixtures/pixel.bin", &[0, 159, 146, 150, 255]),
            ("texture-tool/Cargo.toml", b"[package]\n"),
            ("texture-tool/Cargo.lock", b"version = 4\n"),
            ("texture-tool/src/main.rs", b"fn main() {}\n"),
            // A directory merely *named* `target` is source until it is tagged.
            ("render/target/README.md", b"render targets\n"),
            // A tag without the signature tags nothing.
            ("render/untagged/CACHEDIR.TAG", b"not a signature\n"),
            ("render/untagged/keep.txt", b"kept\n"),
        ];
        for (relative, contents) in kept {
            write(&source, relative, contents);
        }
        for (relative, contents) in [
            ("texture-tool/target/CACHEDIR.TAG", valid_cache_tag()),
            ("texture-tool/target/.rustc_info.json", b"{}".to_vec()),
            ("texture-tool/target/debug/deps/libimage.rlib", vec![1; 64]),
            ("__pycache__/gen_normal.cpython-314.pyc", vec![2; 16]),
            ("tests/__pycache__/test.cpython-314.pyc", vec![2; 16]),
            ("stray.pyc", vec![2; 4]),
            ("node_modules/left-pad/index.js", b"junk".to_vec()),
            (".venv/pyvenv.cfg", b"home = /usr/bin\n".to_vec()),
            (".pytest_cache/CACHEDIR.TAG", valid_cache_tag()),
            (".pytest_cache/v/cache/lastfailed", b"{}".to_vec()),
            (".DS_Store", vec![0; 8]),
            ("tests/.DS_Store", vec![0; 8]),
            ("Thumbs.db", vec![0; 8]),
            ("README.md~", b"backup".to_vec()),
            ("gen_normal.py.orig", b"merge leftover".to_vec()),
            (".gen_normal.py.swp", b"swap".to_vec()),
            ("texture-tool/src/main.rs.bk", b"rustfmt backup".to_vec()),
            (".gitignore", b"target\n".to_vec()),
        ] {
            write(&source, relative, &contents);
        }

        let destination = root.join("bundle").join("tools");
        let copied = copy_bundle_tree(&source, &destination, &BundleFilter::default(), false)
            .expect("the tree copies");

        let expected: BTreeMap<String, Vec<u8>> = kept
            .iter()
            .map(|(relative, contents)| (relative.to_string(), contents.to_vec()))
            .collect();
        assert_eq!(snapshot(&destination), expected);
        assert_eq!(copied, expected.len());
        assert!(
            !destination.join("texture-tool").join("target").exists(),
            "not even the empty directory ships"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// Environment that keeps a git child away from the machine's own
    /// configuration, so these tests see the same rules on every machine.
    fn isolate(command: &mut Command, global_config: &Path) {
        command
            .env("GIT_CONFIG_GLOBAL", global_config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE");
    }

    /// Run git in `root`, failing the test when it cannot. A missing `git`
    /// fails loudly rather than letting the test pass without running.
    fn git(root: &Path, global_config: &Path, args: &[&str]) {
        let mut command = Command::new("git");
        command.arg("-C").arg(root).args(args);
        isolate(&mut command, global_config);
        let output = command.output().unwrap_or_else(|error| {
            panic!("the tool crate's tests need `git` on PATH, and it could not be run: {error}")
        });
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// The filter `for_install` would build, with git's environment pinned.
    fn isolated_filter(install: &Path, global_config: &Path, trees: &[&str]) -> BundleFilter {
        let mut command = ignored_listing_command(install, trees);
        isolate(&mut command, global_config);
        BundleFilter::from_listing(install, command)
    }

    /// In a checkout, the repository's own ignore rules decide — so a rule
    /// added to `.gitignore` needs no mirror in this module. Only *untracked*
    /// ignored paths go: a file committed despite matching a pattern is source,
    /// even inside an ignored directory, and an untracked file nothing ignores
    /// is work in progress that ships.
    /// The builder's global excludes file decides nothing.
    #[test]
    fn a_git_checkout_install_also_drops_what_the_repository_ignores() {
        let root = unique_temp_dir();
        let install = root.join("install");
        fs::create_dir_all(&install).expect("install created");
        // A global configuration naming a global excludes file: the machine
        // rule that must not reach the bundle.
        let global_excludes = root.join("global-excludes");
        fs::write(&global_excludes, "*.machine\n").expect("global excludes written");
        let global_config = root.join("global-config");
        fs::write(
            &global_config,
            format!(
                "[core]\n\texcludesFile = {}\n",
                global_excludes.display().to_string().replace('\\', "/")
            ),
        )
        .expect("global config written");

        git(&install, &global_config, &["init", "--quiet"]);
        write(&install, ".gitignore", b"local-bin/\n*.gen\n");
        write(&install, ".git/info/exclude", b"*.scratch\n");
        write(&install, "tools/gen_normal.py", b"tracked\n");
        write(&install, "tools/untracked_new.py", b"work in progress\n");
        write(
            &install,
            "tools/committed.gen",
            b"committed despite the pattern\n",
        );
        write(&install, "tools/local-bin/agent-helper", b"local binary");
        // Tracked inside an ignored directory: git then lists the directory's
        // untracked files one by one instead of the directory as one entry.
        write(
            &install,
            "tools/local-bin/tracked-tool",
            b"committed tool\n",
        );
        write(&install, "tools/nested/out.gen", b"generated");
        write(&install, "tools/nested/kept.txt", b"kept\n");
        write(
            &install,
            "tools/notes.scratch",
            b"excluded for this repository",
        );
        write(
            &install,
            "tools/only-here.machine",
            b"globally ignored, still ships",
        );
        // A decomposed name (`e` + combining acute): git must report it in the
        // form the directory holds, or the ignored file would ship.
        write(&install, "tools/cafe\u{301}.gen", b"generated");
        git(&install, &global_config, &["add", "tools/gen_normal.py"]);
        git(
            &install,
            &global_config,
            &["add", "--force", "tools/committed.gen"],
        );
        git(
            &install,
            &global_config,
            &["add", "--force", "tools/local-bin/tracked-tool"],
        );

        let filter = isolated_filter(&install, &global_config, &["tools"]);
        let destination = root.join("bundle").join("tools");
        copy_bundle_tree(&install.join("tools"), &destination, &filter, false)
            .expect("the tree copies");

        let shipped: Vec<String> = snapshot(&destination).into_keys().collect();
        assert_eq!(
            shipped,
            [
                "committed.gen",
                "gen_normal.py",
                "local-bin/tracked-tool",
                "nested/kept.txt",
                "only-here.machine",
                "untracked_new.py"
            ]
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// A bundle under a checkout's ignored `dist/` is an install git would call
    /// wholly ignored. It is not the top of a work tree, so git is not asked and
    /// its trees copy whole.
    #[test]
    fn an_install_inside_another_repositorys_ignored_directory_copies_whole() {
        let root = unique_temp_dir();
        let checkout = root.join("checkout");
        fs::create_dir_all(&checkout).expect("checkout created");
        let global_config = root.join("global-config");
        fs::write(&global_config, "").expect("global config written");
        git(&checkout, &global_config, &["init", "--quiet"]);
        write(&checkout, ".gitignore", b"/dist/\n");
        let install = checkout.join("dist").join("postretro-sdk");
        write(&install, "tools/gen_normal.py", b"shipped\n");

        let filter = BundleFilter::for_install(&install, &["tools"]);
        let destination = root.join("bundle").join("tools");
        let copied = copy_bundle_tree(&install.join("tools"), &destination, &filter, false)
            .expect("the tree copies");

        assert_eq!(copied, 1);
        assert!(destination.join("gen_normal.py").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    /// When git cannot answer, the copy falls back to the structural rule and
    /// the reason is carried, not a generic note.
    #[test]
    fn a_listing_git_cannot_produce_reports_why() {
        let root = unique_temp_dir();
        let reason = git_ignored_paths(&root, Command::new(root.join("no-such-git")))
            .expect_err("a missing program cannot list");
        assert!(reason.starts_with("git could not be run:"), "{reason}");

        // Not a repository: git itself refuses, and its own message is kept.
        let global_config = root.join("global-config");
        fs::write(&global_config, "").expect("global config written");
        let mut command = ignored_listing_command(&root, &["tools"]);
        isolate(&mut command, &global_config);
        command.env("GIT_CEILING_DIRECTORIES", &root);
        let reason = git_ignored_paths(&root, command).expect_err("no repository to list");
        assert!(reason.starts_with("git exit"), "{reason}");
        assert!(reason.contains("not a git repository"), "{reason}");
        let _ = fs::remove_dir_all(&root);
    }
}
