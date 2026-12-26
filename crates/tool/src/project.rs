//! Project discovery: the `postretro.toml` marker and every path derived from it.
//!
//! `postretro` ships inside distributions, so it can resolve nothing at
//! compile time — `env!("CARGO_MANIFEST_DIR")` would bake the build machine's
//! absolute path into a binary a stranger runs (`ui.md` §5). Every path the tool
//! touches therefore hangs off one runtime anchor: the directory holding the
//! nearest `postretro.toml`, found by walking parents of the working directory
//! the way cargo finds `Cargo.toml`.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging

use std::path::{Path, PathBuf};

use crate::flag::match_flag;
use crate::manifest::Manifest;

/// The project marker. Its directory is the project root.
pub(crate) const MARKER_FILE: &str = "postretro.toml";

/// Disposable build scratch, beside the project rather than inside its content
/// (`build_pipeline.md` §Build Cache). `prl-build`'s own fallback would land it
/// among the author's `.map` sources, so the tool always names it explicitly.
const CACHE_DIR: &str = ".build-caches";

/// How the caller named the project, before any of it is opened.
///
/// A project is passable as an argument — `--project <dir>` names the directory,
/// `--manifest <file>` names the marker itself. The walk up from the working
/// directory is the convenience for when you are already standing inside one,
/// not the contract. This deliberately has nothing to do with the install root
/// (`engine_trees.rs`): the two lookups are independent and neither falls back
/// to the other.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ProjectLocation {
    manifest: Option<PathBuf>,
    directory: Option<PathBuf>,
}

impl ProjectLocation {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn manifest(&self) -> Option<&Path> {
        self.manifest.as_deref()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    /// Record a recognized project flag, in split (`--flag value`) or equals
    /// (`--flag=value`) form. Returns `0` when `token` names neither flag,
    /// leaving the caller's own flag handling to run; otherwise the number of
    /// argument-list tokens consumed (1 or 2), for the caller to advance by.
    pub(crate) fn absorb(
        &mut self,
        token: &str,
        next: Option<&std::ffi::OsString>,
    ) -> Result<usize, String> {
        for flag in ["--manifest", "--project"] {
            let Some(matched) = match_flag(token, next, flag) else {
                continue;
            };
            let value = matched
                .value
                .ok_or_else(|| format!("{flag} requires a path"))?;
            let slot = match flag {
                "--manifest" => &mut self.manifest,
                "--project" => &mut self.directory,
                _ => unreachable!("only the two flags above are matched"),
            };
            if slot.replace(PathBuf::from(value.into_owned())).is_some() {
                return Err(format!("{flag} may be given only once"));
            }
            return Ok(matched.tokens);
        }
        Ok(0)
    }

    /// Resolve relative flag values against the directory the caller stood in.
    pub(crate) fn rebase(&mut self, invocation_dir: &Path) {
        for slot in [&mut self.manifest, &mut self.directory] {
            if let Some(path) = slot.as_ref().filter(|path| !path.is_absolute()) {
                *slot = Some(invocation_dir.join(path));
            }
        }
    }

    /// Open the named project, or walk up from `working_directory`.
    pub(crate) fn open(&self, working_directory: &Path) -> Result<Project, String> {
        match (&self.manifest, &self.directory) {
            (Some(_), Some(_)) => Err(
                "--manifest and --project name the same thing two ways; give only one".to_string(),
            ),
            (Some(manifest), None) => Project::open(manifest),
            (None, Some(directory)) => {
                let manifest = directory.join(MARKER_FILE);
                if !manifest.is_file() {
                    return Err(format!(
                        "--project {} holds no {MARKER_FILE}",
                        directory.display()
                    ));
                }
                Project::open(&manifest)
            }
            (None, None) => Project::discover(working_directory),
        }
    }
}

/// A discovered project: its root, its marker, and the parsed manifest.
#[derive(Debug, Clone)]
pub(crate) struct Project {
    root: PathBuf,
    manifest_path: PathBuf,
    manifest: Manifest,
}

impl Project {
    /// Walk parents of `start` for the nearest `postretro.toml` and open it.
    pub(crate) fn discover(start: &Path) -> Result<Self, String> {
        let manifest_path = find_marker(start, |path| path.is_file()).ok_or_else(|| {
            format!(
                "no {MARKER_FILE} found in {} or any parent directory\n\n\
                 A Postretro project is a directory holding {MARKER_FILE}. Run the \
                 tool from inside one, or pass --manifest <path>.",
                start.display()
            )
        })?;
        Self::open(&manifest_path)
    }

    /// The project holding `start`, or `None` when no parent holds a marker.
    /// A marker that is found but does not read is an error, never `None`:
    /// a caller that skips a missing project must not skip a broken one.
    pub(crate) fn discover_if_any(start: &Path) -> Result<Option<Self>, String> {
        find_marker(start, |path| path.is_file())
            .map(|manifest_path| Self::open(&manifest_path))
            .transpose()
    }

    /// The project above `file`, found by walking up from its folder whatever
    /// the working directory; the file itself need not exist. `None` outside
    /// any project, and a broken marker is an error, as in
    /// [`Project::discover_if_any`].
    pub(crate) fn above(file: &Path) -> Result<Option<Self>, String> {
        let folder = file
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        match std::fs::canonicalize(folder) {
            Ok(start) => Self::discover_if_any(&start),
            Err(_) => Ok(None),
        }
    }

    /// Open a project from an explicit marker path; its parent is the root.
    pub(crate) fn open(manifest_path: &Path) -> Result<Self, String> {
        let manifest = Manifest::read(manifest_path)?;
        let root = manifest_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                format!(
                    "project manifest {} has no parent directory to use as the project root",
                    manifest_path.display()
                )
            })?;
        Ok(Self {
            root,
            manifest_path: manifest_path.to_path_buf(),
            manifest,
        })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn manifest_path(&self) -> &Path {
        &self.manifest_path
    }

    pub(crate) fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Resolve a project-relative path recorded in the manifest.
    pub(crate) fn join(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// The authored mod tree this project builds from.
    pub(crate) fn mod_root(&self) -> PathBuf {
        self.join(&self.manifest.package.mod_root)
    }

    /// The mod root relative to the project root, `content/<mod>` — the path a
    /// distribution publishes the mod tree under. A distribution honors the
    /// declared mod name rather than renaming to a fixed `content/base`, so the
    /// engine's own bare-launch default (`content/dev`) matches what a payload
    /// of this project ships. The manifest names only the mod and the tool
    /// places it under `content/` (`manifest/mod.rs`), so the runtime's `baked/`
    /// grandparent derivation (`build_pipeline.md` §Baked texture mips) holds
    /// for whatever it names.
    pub(crate) fn mod_root_rel(&self) -> &str {
        &self.manifest.package.mod_root
    }

    /// The mod's declared name — what the engine's `--mod` takes.
    pub(crate) fn mod_name(&self) -> &str {
        &self.manifest.package.mod_name
    }

    /// The directory that *contains* `materials/` — what both `prl-build` and
    /// the engine mean by `--baked-root` (`build_pipeline.md` §Baked texture
    /// mips). In the engine's own repository this is `<workspace>/baked`, the
    /// same directory the compiler's `Cargo.toml` walk resolves.
    pub(crate) fn baked_root(&self) -> PathBuf {
        self.join("baked")
    }

    pub(crate) fn materials_root(&self) -> PathBuf {
        self.baked_root().join("materials")
    }

    /// `prl-build`'s stage cache. The `prl-cache` leaf matches the compiler's own
    /// default layout, so naming it explicitly relocates nothing for an in-repo
    /// project — it only stops the fallback landing in the map's own directory.
    pub(crate) fn stage_cache_dir(&self) -> PathBuf {
        self.join(CACHE_DIR).join("prl-cache")
    }

    /// Scratch for the emitted entry script. Outside the payload root, so the
    /// stages before assembly still write nothing into it.
    pub(crate) fn scratch_root(&self) -> PathBuf {
        self.join(CACHE_DIR).join("dist-work")
    }

    /// The default distribution output root. Payload containment anchors here.
    pub(crate) fn output_root(&self) -> PathBuf {
        self.join("dist")
    }

    /// Build a project without touching a filesystem, for tests elsewhere in the
    /// crate that need one of its derived paths.
    #[cfg(test)]
    pub(crate) fn for_test(root: &str, name: &str, mod_name: &str) -> Self {
        let root = PathBuf::from(root);
        Self {
            manifest_path: root.join(MARKER_FILE),
            manifest: Manifest::parse(&format!(
                "[package]\nname = \"{name}\"\nmod = \"{mod_name}\"\n"
            ))
            .expect("test project manifest parses"),
            root,
        }
    }
}

/// Walk `start` and its parents for the first directory holding the marker.
///
/// `is_file` is injected so the walk itself is testable without a filesystem.
fn find_marker(start: &Path, is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut candidate = Some(start);
    while let Some(directory) = candidate {
        let marker = directory.join(MARKER_FILE);
        if is_file(&marker) {
            return Some(marker);
        }
        candidate = directory.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::fs;

    struct TempProject {
        root: PathBuf,
    }

    impl TempProject {
        fn new() -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time follows Unix epoch")
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "postretro-project-location-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&root).expect("temporary project created");
            Self { root }
        }
    }

    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn marker_walk_stops_at_the_nearest_ancestor_holding_it() {
        let root = Path::new("/projects/game");
        let marker = root.join(MARKER_FILE);

        assert_eq!(
            find_marker(Path::new("/projects/game/levels/maps"), |path| path
                == marker),
            Some(marker.clone()),
        );
        assert_eq!(find_marker(root, |path| path == marker), Some(marker));
    }

    #[test]
    fn marker_walk_prefers_the_deepest_project_when_projects_nest() {
        let outer = Path::new("/projects/game").join(MARKER_FILE);
        let inner = Path::new("/projects/game/expansion").join(MARKER_FILE);

        assert_eq!(
            find_marker(Path::new("/projects/game/expansion/maps"), |path| path
                == outer
                || path == inner),
            Some(inner),
        );
    }

    /// A project is passable as an argument; the walk up is the convenience for
    /// standing inside one, not the contract.
    #[test]
    fn a_named_project_directory_is_opened_without_any_walk() {
        let temp = TempProject::new();
        let project_dir = temp.root.join("game");
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(
            project_dir.join(MARKER_FILE),
            "[package]\nname = \"g\"\nmod = \"base\"\n",
        )
        .unwrap();

        let mut location = ProjectLocation::default();
        assert_eq!(
            location.absorb("--project", Some(&OsString::from(&project_dir))),
            Ok(2)
        );
        // Opened from a directory that is not inside the project at all.
        let project = location
            .open(&temp.root)
            .expect("a named project needs no walk");
        assert_eq!(project.root(), project_dir);
    }

    #[test]
    fn a_named_project_directory_without_a_marker_says_so() {
        let temp = TempProject::new();
        let bare = temp.root.join("not-a-project");
        fs::create_dir_all(&bare).unwrap();

        let mut location = ProjectLocation::default();
        location
            .absorb("--project", Some(&OsString::from(&bare)))
            .unwrap();
        let error = location
            .open(&temp.root)
            .expect_err("a directory without the marker is not a project");
        assert!(error.contains(MARKER_FILE), "{error}");
        assert!(error.contains(&bare.display().to_string()), "{error}");
    }

    /// `--project` and `--manifest` name the same thing two ways. Accepting both
    /// would mean silently picking one.
    #[test]
    fn naming_the_project_two_ways_at_once_is_refused() {
        let mut location = ProjectLocation::default();
        location
            .absorb("--manifest", Some(&OsString::from("/a/postretro.toml")))
            .unwrap();
        location
            .absorb("--project", Some(&OsString::from("/b")))
            .unwrap();

        let error = location
            .open(Path::new("/cwd"))
            .expect_err("two names for one project is ambiguous");
        assert!(error.contains("--manifest"), "{error}");
        assert!(error.contains("--project"), "{error}");
    }

    /// Regression: `absorb` recognized only `--project <dir>`, so
    /// `--project=../game` compared unequal to the split form and fell through
    /// as an unrecognized token — which `run` forwards straight to the engine
    /// (`run.rs`), silently launching whatever project the working directory
    /// happened to hold instead of the one named.
    #[test]
    fn the_equals_form_is_absorbed_and_consumes_one_token() {
        let mut location = ProjectLocation::default();
        assert_eq!(
            location.absorb("--project=../game", None),
            Ok(1),
            "the equals form is recognized and consumes only its own token"
        );
        assert_eq!(location.directory(), Some(Path::new("../game")));

        let mut location = ProjectLocation::default();
        assert_eq!(location.absorb("--manifest=/a/postretro.toml", None), Ok(1));
        assert_eq!(location.manifest(), Some(Path::new("/a/postretro.toml")));
    }

    /// A repeat is a repeat whichever form it is spelled in — mixing split and
    /// equals must not let a second value slip past the "given twice" guard.
    #[test]
    fn given_twice_errors_across_split_and_equals_forms() {
        let mut location = ProjectLocation::default();
        location
            .absorb("--project", Some(&OsString::from("a")))
            .unwrap();
        let error = location
            .absorb("--project=b", None)
            .expect_err("a second --project in the other form is still a repeat");
        assert!(error.contains("--project"), "{error}");
        assert!(error.contains("only once"), "{error}");
    }

    /// `--project=` names the flag but supplies nothing after the `=`; that is
    /// a caller mistake, not an intentionally blank project directory.
    #[test]
    fn an_empty_equals_value_is_an_error_not_a_silent_empty_path() {
        let mut location = ProjectLocation::default();
        let error = location
            .absorb("--project=", None)
            .expect_err("an empty value after `=` must not be accepted silently");
        assert!(error.contains("--project"), "{error}");
        assert!(location.directory().is_none());
    }

    /// Mutual exclusion holds no matter which form named each flag.
    #[test]
    fn mutual_exclusion_holds_across_split_and_equals_forms() {
        let mut location = ProjectLocation::default();
        location
            .absorb("--manifest=/a/postretro.toml", None)
            .unwrap();
        location
            .absorb("--project", Some(&OsString::from("/b")))
            .unwrap();

        let error = location
            .open(Path::new("/cwd"))
            .expect_err("two names for one project is ambiguous regardless of form");
        assert!(error.contains("--manifest"), "{error}");
        assert!(error.contains("--project"), "{error}");
    }

    #[test]
    fn project_flags_rebase_onto_the_directory_the_caller_stood_in() {
        let mut location = ProjectLocation::default();
        location
            .absorb("--project", Some(&OsString::from("game")))
            .unwrap();
        location.rebase(Path::new("/work"));
        assert_eq!(
            location.directory(),
            Some(Path::new("/work").join("game").as_path())
        );
    }

    #[test]
    fn marker_walk_reports_absence_rather_than_guessing_a_root() {
        assert_eq!(find_marker(Path::new("/projects/game"), |_| false), None);
    }

    fn project(root: &str, mod_name: &str) -> Project {
        Project::for_test(root, "game", mod_name)
    }

    #[test]
    fn derived_paths_all_hang_off_the_marker_directory() {
        let project = project("/projects/game", "core");

        assert_eq!(project.root(), Path::new("/projects/game"));
        assert_eq!(project.mod_name(), "core");
        assert_eq!(project.mod_root_rel(), "content/core");
        assert_eq!(project.mod_root(), Path::new("/projects/game/content/core"));
        assert_eq!(project.baked_root(), Path::new("/projects/game/baked"));
        assert_eq!(
            project.materials_root(),
            Path::new("/projects/game/baked/materials")
        );
        assert_eq!(
            project.stage_cache_dir(),
            Path::new("/projects/game/.build-caches/prl-cache")
        );
        assert_eq!(
            project.scratch_root(),
            Path::new("/projects/game/.build-caches/dist-work")
        );
        assert_eq!(project.output_root(), Path::new("/projects/game/dist"));
    }

    /// The compiler's `Cargo.toml` walk resolves `<workspace>/baked/materials`
    /// and the engine's grandparent walk resolves `<tree>/baked/materials`. The
    /// tool's override must name that same directory, or it reintroduces the
    /// silent placeholder degradation the flag exists to close.
    #[test]
    fn baked_root_is_the_parent_of_materials_on_both_sides() {
        let project = project("/projects/game", "base");
        assert_eq!(
            project.baked_root().join("materials"),
            project.materials_root()
        );
    }
}
