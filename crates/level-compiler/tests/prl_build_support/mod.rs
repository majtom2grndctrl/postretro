// The `prl-build` command the integration suites bake through, with the
// lightmap reach cull's verify mode on as in every test bake, and the
// directories those bakes write into.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Exact skips)

#![allow(dead_code)] // Each suite uses a different subset.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use postretro_level_compiler::texture_mips::{bake_sprite_collection, bake_world_texture_mips};
use postretro_level_format::prm::cache_filename_for_key;
use postretro_level_format::sprite_collection::list_sprite_root;

/// `1` turns the reach cull's verify mode on, `0` off. Verify mode reads
/// neither the lightmap layer cache nor the `lightmap_section` memo, so a
/// bake whose test asserts their hits sets it to `0`.
pub const REACH_VERIFY_ENV: &str = "POSTRETRO_LIGHTMAP_REACH_VERIFY";

/// `prl-build` with reach verify mode on, whatever the caller's shell sets.
pub fn prl_build() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_prl-build"));
    command.env(REACH_VERIFY_ENV, "1");
    command
}

/// A fixture's own directory, emptied and recreated on each call:
/// `<test target tmpdir>/<test binary>/<process id>/<name>`. A fixture a
/// `static` holds is never dropped, so a `TempDir` there would leak a full
/// bake per test run; one path per (process, fixture) keeps one copy. Each
/// process holds an advisory lock on `<process id>.lock` beside its
/// directory for its life, so two runs of one test binary at once each get
/// their own, and the first call reaps every sibling directory whose lock no
/// live process holds: leftovers stay bounded to the runs alive at once.
pub fn fixture_dir(name: &str) -> PathBuf {
    let dir = process_dir().join(name);
    clear_dir(&dir);
    std::fs::create_dir_all(&dir)
        .unwrap_or_else(|error| panic!("create fixture directory {}: {error}", dir.display()));
    dir
}

/// This process's fixture directory, locked and with stale siblings reaped
/// on first use.
fn process_dir() -> &'static Path {
    static DIR: OnceLock<(PathBuf, File)> = OnceLock::new();
    &DIR.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(env!("CARGO_CRATE_NAME"));
        std::fs::create_dir_all(&root)
            .unwrap_or_else(|error| panic!("create fixture root {}: {error}", root.display()));
        let id = std::process::id().to_string();
        let lock_path = root.join(format!("{id}.lock"));
        // A reaper removes an old lock file only while holding it, so a lock
        // taken on a file it then unlinked is no lock: take it again until
        // the file locked is still the one at the path.
        let lock = loop {
            let lock = File::create(&lock_path)
                .unwrap_or_else(|error| panic!("create {}: {error}", lock_path.display()));
            lock.lock()
                .unwrap_or_else(|error| panic!("lock {}: {error}", lock_path.display()));
            if lock_path.exists() {
                break lock;
            }
        };
        // The directory is made only under the lock, and a reaper removes a
        // directory only while holding its lock, so a process reusing a dead
        // one's id never loses its directory to a reaper.
        let dir = root.join(&id);
        clear_dir(&dir);
        reap_stale(&root, &id);
        (dir, lock)
    })
    .0
}

/// How long a dead process's lock file stays before it is removed: long past
/// the instant between a live process creating it and locking it.
const STALE_LOCK_AGE: Duration = Duration::from_secs(60);

/// Remove every directory under `root` but `own` that no live process holds
/// the lock for: a dead process's, or one left by an older layout without
/// locks. A dead process's lock file goes too, once old.
fn reap_stale(root: &Path, own: &str) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name == own {
                continue;
            }
            // A directory of an older layout has no lock; a dead process's
            // is removed under its lock, held until it is gone.
            let guard = match name.parse::<u32>() {
                Ok(_) => match take_unheld(&root.join(format!("{name}.lock"))) {
                    Some(guard) => guard,
                    None => continue,
                },
                Err(_) => None,
            };
            // Best effort: another reaper may be removing it too.
            let _ = std::fs::remove_dir_all(&path);
            drop(guard);
            continue;
        }
        if let Some(id) = name.strip_suffix(".lock")
            && id != own
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > STALE_LOCK_AGE))
            && let Some(Some(guard)) = take_unheld(&path)
        {
            let _ = std::fs::remove_file(&path);
            drop(guard);
        }
    }
}

/// The lock at `path` taken where no live process holds it, held by the
/// returned file until it drops (`Some(None)` where no lock file exists),
/// or `None` where a live process holds it. A lock that cannot be read is
/// treated as held, so nothing is removed.
fn take_unheld(path: &Path) -> Option<Option<File>> {
    let Ok(file) = OpenOptions::new().write(true).open(path) else {
        return Some(None);
    };
    matches!(file.try_lock(), Ok(())).then_some(Some(file))
}

fn clear_dir(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("clear fixture directory {}: {error}", dir.display()),
    }
}

/// Where one build writes: a fresh temporary directory, removed with its
/// owner, or a [`fixture_dir`] for a build a `static` holds.
pub enum BuildDir {
    Temp(tempfile::TempDir),
    Fixture(PathBuf),
}

impl BuildDir {
    pub fn temp() -> Self {
        Self::Temp(tempfile::tempdir().expect("create build directory"))
    }

    pub fn fixture(name: &str) -> Self {
        Self::Fixture(fixture_dir(name))
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Temp(dir) => dir.path(),
            Self::Fixture(dir) => dir,
        }
    }
}

fn dev_textures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .join("content")
        .join("dev")
        .join("textures")
}

/// Link the workspace's dev textures into the content root `root` as
/// `root/textures`, where `prl-build` looks for a map's textures beside its
/// `maps/` directory. Unix links them; Windows makes a directory junction,
/// which needs no privilege. Removing `root` removes the link, never the
/// textures: `std::fs::remove_dir_all` does not follow links or junctions.
///
/// Fails unless the link reads back the textures: a build without them
/// bakes every face with the missing-diffuse checkerboard (magenta and
/// black), whose bounce light no shipped map has.
// Regression: the mover suites linked the textures on Unix only, so every
// Windows bake read the checkerboard and the low-against-high rest gate
// measured 65 levels on `mover-closet` (10.75 with the textures).
pub fn link_dev_textures(root: &Path) {
    let textures = dev_textures();
    let link = root.join("textures");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&textures, &link).expect("link the dev textures");
    #[cfg(windows)]
    {
        let output = Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&textures)
            .output()
            .expect("spawn mklink");
        assert!(
            output.status.success(),
            "junction the dev textures at {}: {}{}",
            link.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(
        std::fs::read_dir(&link).is_ok_and(|mut entries| entries.next().is_some()),
        "the dev textures read back through {}",
        link.display()
    );
}

/// What this process baked into its shared baked root: the brush textures
/// covered, and the sidecar files that must be there and no others.
struct BakedTextures {
    names: BTreeSet<String>,
    sidecars: BTreeSet<String>,
}

static BAKED_TEXTURES: Mutex<BakedTextures> = Mutex::new(BakedTextures {
    names: BTreeSet::new(),
    sidecars: BTreeSet::new(),
});

fn shared_baked_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| fixture_dir("shared-baked-root"))
}

/// The `--baked-root` this process's builds share, holding the sidecar of
/// every texture on `map_text`'s brush sides and of every sprite collection,
/// for a map whose textures are the linked dev tree's ([`link_dev_textures`]).
///
/// Each texture is baked here once, before the first build that reads it
/// spawns, so `prl-build` only reads: two compilers racing to replace one
/// sidecar can fail on Windows, where a rename over an open file is refused.
/// A sidecar is named by its sources' content, so a later map's textures add
/// files and rewrite none. [`assert_shared_baked_root_only_read`] holds
/// builds to that.
///
/// Not for a test of the texture bake itself: every build here is served
/// its sidecars, and counts its Materials units cached.
pub fn shared_baked_root(map_text: &str) -> &'static Path {
    let root = shared_baked_dir();
    let mut baked = BAKED_TEXTURES
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let missing: Vec<String> = brush_textures(map_text)
        .difference(&baked.names)
        .cloned()
        .collect();
    if baked.names.is_empty() {
        // Every build bakes every collection, whatever its map names.
        baked.sidecars.extend(
            list_sprite_root(&dev_textures())
                .collections
                .iter()
                .filter_map(|sprite| bake_sprite_collection(sprite, &root.join("materials")))
                .map(|(key, _)| format!("{}.prm", cache_filename_for_key(&key))),
        );
    }
    if !missing.is_empty() {
        let (keys, _) = bake_world_texture_mips(&missing, &dev_textures(), &root.join("materials"))
            .expect("bake the dev textures' sidecars");
        // An all-zero key is a name with no source: it has no sidecar.
        baked.sidecars.extend(
            keys.values()
                .filter(|key| **key != [0; 32])
                .map(|key| format!("{}.prm", cache_filename_for_key(key))),
        );
        baked.names.extend(missing);
    }
    root
}

/// Assert no build wrote to the shared baked root: it holds the sidecars
/// [`shared_baked_root`] baked and nothing else. Called after each build
/// that reads it.
pub fn assert_shared_baked_root_only_read() {
    let extra: Vec<String> = {
        let baked = BAKED_TEXTURES
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::fs::read_dir(shared_baked_dir().join("materials"))
            .expect("list the shared sidecars")
            .map(|entry| {
                let name = entry.expect("shared sidecar").file_name();
                name.to_string_lossy().into_owned()
            })
            .filter(|name| !baked.sidecars.contains(name))
            .collect()
    };
    assert!(
        extra.is_empty(),
        "a build wrote to the shared baked root, so its map reads a texture that is on no brush \
         side and in no sprite collection; give it a baked root of its own: {extra:?}"
    );
}

/// The texture on every brush side of `map_text`.
fn brush_textures(map_text: &str) -> BTreeSet<String> {
    map_text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('('))
        .map(|side| {
            let texture = side
                .splitn(4, ')')
                .nth(3)
                .unwrap_or_else(|| panic!("three plane points in {side}"))
                .trim_start();
            match texture.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next(),
                None => texture.split_whitespace().next(),
            }
            .unwrap_or_else(|| panic!("a texture in {side}"))
            .to_owned()
        })
        .collect()
}

/// Copy the directory tree `from` into `to`, as a warm build's cache copy.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create cache copy");
    for entry in std::fs::read_dir(from).expect("list cache") {
        let entry = entry.expect("cache entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("cache entry type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy cache entry");
        }
    }
}

/// Header bytes ahead of a cache entry's stored payload: codec marker, raw
/// length and blake3 digest (`cache/entry_file.rs`).
pub const CACHE_ENTRY_HEADER_BYTES: usize = 4 + 8 + 32;

/// The raw payload of a cache entry file's bytes, decoding a zstd-coded
/// (`PRZ3`) entry; `None` for any other marker or a frame that fails to
/// decode. The digest is not checked: a test reads entries its own builds
/// wrote.
pub fn cache_entry_payload(file: &[u8]) -> Option<Vec<u8>> {
    let stored = file.get(CACHE_ENTRY_HEADER_BYTES..)?;
    match file.get(..4)? {
        b"PRC3" => Some(stored.to_vec()),
        b"PRZ3" => zstd::decode_all(stored).ok(),
        _ => None,
    }
}

/// The Build Summary row `label` as a sub-row of `parent`: among the rows
/// indented one level past the top-level rows that follow `parent`'s row in
/// `output`'s Build Summary, before the next top-level row. Panics when the
/// summary, `parent` or the sub-row is missing (`reporter/timing_rows.rs`).
pub fn summary_sub_row<'a>(output: &'a str, parent: &str, label: &str) -> &'a str {
    let row = |line: &str, indent: &str, name: &str| {
        line.strip_prefix(indent)
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| rest.starts_with(' '))
    };
    let mut lines = output
        .lines()
        .skip_while(|line| *line != "Build Summary:")
        .skip_while(|line| !row(line, "  ", parent));
    lines
        .next()
        .unwrap_or_else(|| panic!("no Build Summary row `{parent}` in\n{output}"));
    lines
        .take_while(|line| line.starts_with("    "))
        .find(|line| row(line, "    ", label))
        .unwrap_or_else(|| panic!("no `{label}` sub-row under `{parent}` in\n{output}"))
}
