// The warm-equals-cold acceptance matrix's fixture family and harness: two sealed rooms
// with a crate, a doorway wall, editor groups (a single-instance linked table, a lamp and
// a bench linked twice, one instance a quarter-turn), coincident faces, four point lights
// and a sun; built through `prl-build` cold into a cache, warm over a copy of it, and cold
// with `--no-cache`. A warm PRL must equal the cold one byte for byte; on a difference the
// harness names the differing sections and re-runs both builds with chart hash dumps to
// name the first differing dump file.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

#![allow(dead_code)] // Each suite uses a different subset.

pub mod props;
mod scene;

pub use scene::*;

use std::collections::{BTreeMap, HashMap};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use postretro_level_format::{read_container, read_section_data};
use postretro_telemetry::{Envelope, Kind, TELEMETRY_ENV};
use serde_json::Value;

use crate::prl_build_support::{
    BuildDir, REACH_VERIFY_ENV, copy_dir, link_dev_textures, prl_build,
};

// ---- builds ----

/// Where a build reads and writes its cache.
pub enum Cache<'a> {
    /// `--no-cache`.
    Cold,
    /// `--cache-dir <state>/cache`, sidecars under `<state>/baked`.
    Warm(&'a Path),
}

/// One build's PRL, logs and telemetry.
pub struct Built {
    _dir: BuildDir,
    pub prl: PathBuf,
    pub stdout: String,
    pub stderr: String,
    pub events: Vec<Envelope>,
}

/// Worker count per build: the suite runs several builds at once.
pub const JOBS: &str = "3";

/// Build `scene` as `MAP_NAME` in a fresh content root (or under
/// `worktree`, a directory standing for a second checkout of the map).
pub fn build(scene: &Scene, cache: Cache<'_>, extra: &[&str]) -> Built {
    build_at(scene, cache, extra, None)
}

pub fn build_at(scene: &Scene, cache: Cache<'_>, extra: &[&str], worktree: Option<&Path>) -> Built {
    build_named(scene, cache, extra, worktree, MAP_NAME)
}

/// [`build_at`] with the map file named `name`: another map, to the cache.
pub fn build_named(
    scene: &Scene,
    cache: Cache<'_>,
    extra: &[&str],
    worktree: Option<&Path>,
    name: &str,
) -> Built {
    let dir = BuildDir::temp();
    let root = worktree.unwrap_or(dir.path());
    let maps = root.join("maps");
    std::fs::create_dir_all(&maps).expect("create maps directory");
    if !root.join("textures").exists() {
        link_dev_textures(root);
    }
    let input = maps.join(name);
    std::fs::write(&input, scene.text()).expect("write fixture map");
    let prl = dir.path().join("warm-matrix.prl");
    let sink = dir.path().join("telemetry.jsonl");
    let mut command = prl_build();
    command
        .env("RUST_LOG", "info")
        .env(TELEMETRY_ENV, &sink)
        .arg(&input)
        .arg("-o")
        .arg(&prl)
        .args(["--no-tui", "--jobs", JOBS])
        .args(["--sh-probe-spacing", "2", "--lightmap-density", "0.5"]);
    match cache {
        Cache::Cold => {
            command.arg("--no-cache");
        }
        Cache::Warm(state) => {
            command
                .env(REACH_VERIFY_ENV, "0")
                .arg("--cache-dir")
                .arg(state.join("cache"))
                .arg("--baked-root")
                .arg(state.join("baked"));
        }
    }
    let output = command.args(extra).output().expect("spawn prl-build");
    let (stdout, stderr) = (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    );
    assert!(
        output.status.success(),
        "prl-build failed\n{stdout}{stderr}"
    );
    let events = std::fs::read_to_string(&sink)
        .expect("telemetry sink")
        .lines()
        .map(|line| Envelope::parse_line(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    Built {
        _dir: dir,
        prl,
        stdout,
        stderr,
        events,
    }
}

/// A fresh build state holding `scene` built into its cache.
pub fn seeded(scene: &Scene) -> tempfile::TempDir {
    seeded_at(scene, None)
}

/// [`seeded`] with the map under `worktree`.
pub fn seeded_at(scene: &Scene, worktree: Option<&Path>) -> tempfile::TempDir {
    let state = tempfile::tempdir().expect("build state");
    build_at(scene, Cache::Warm(state.path()), &[], worktree);
    state
}

/// A copy of the build state at `state`.
pub fn copied(state: &Path) -> tempfile::TempDir {
    let copy = tempfile::tempdir().expect("build state copy");
    copy_dir(state, copy.path());
    copy
}

/// The PRL `scene` packs built cold (`--no-cache`), the reference a warm
/// build must equal. Each distinct reference is baked once per test process,
/// and concurrent callers wait for that one bake: a panic in it leaves the
/// next caller to bake again.
///
/// The key is the whole map text. Every other input to the bake (the map's
/// file name, the flags, the environment, the worker count, the linked dev
/// textures) is one [`build`] fixes for every reference, so this takes none
/// of them as a parameter. A test that two cold bakes agree calls [`build`].
pub fn cold_reference(scene: &Scene) -> Arc<[u8]> {
    type Reference = Arc<OnceLock<Arc<[u8]>>>;
    static REFERENCES: Mutex<BTreeMap<String, Reference>> = Mutex::new(BTreeMap::new());
    let reference = Arc::clone(
        REFERENCES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(scene.text())
            .or_default(),
    );
    let prl = reference.get_or_init(|| {
        let cold = build(scene, Cache::Cold, &[]);
        std::fs::read(&cold.prl).expect("cold PRL").into()
    });
    Arc::clone(prl)
}

/// Build `scene` warm over `state` (in place), then cold, and assert the
/// PRLs are byte-identical. On a difference, `diagnose_from` (a state to
/// rebuild the warm side from) lets the failure name the first differing
/// chart dump file. The warm build.
pub fn warm_equals_cold(
    case: &str,
    scene: &Scene,
    state: &Path,
    diagnose_from: Option<&Path>,
) -> Built {
    warm_equals_cold_at(case, scene, state, diagnose_from, None)
}

/// [`warm_equals_cold`] with the warm build's map under `worktree`: a map
/// path that outlives the build, as the cache's use records need for a
/// sweep to tell the map's newest build.
pub fn warm_equals_cold_at(
    case: &str,
    scene: &Scene,
    state: &Path,
    diagnose_from: Option<&Path>,
    worktree: Option<&Path>,
) -> Built {
    let warm = build_at(scene, Cache::Warm(state), &[], worktree);
    assert_same_prl(case, scene, &warm, &cold_reference(scene), diagnose_from);
    warm
}

/// Assert `warm`'s PRL is byte-identical to `cold`, naming the differing
/// sections and, when `diagnose_from` is given, the differing chart dumps.
pub fn assert_same_prl(
    case: &str,
    scene: &Scene,
    warm: &Built,
    cold: &[u8],
    diagnose_from: Option<&Path>,
) {
    let warm = std::fs::read(&warm.prl).expect("warm PRL");
    if warm == cold {
        return;
    }
    let sections = differing_sections(&warm, cold);
    let dumps = diagnose_from.map_or_else(
        || "no dump: no state to rebuild from".to_owned(),
        |state| differing_dumps(scene, state),
    );
    panic!(
        "{case}: warm PRL ({} B) differs from cold ({} B); sections differing (id: warm B / cold B): \
         {sections:?}; pre-encode chart dumps: {dumps}",
        warm.len(),
        cold.len()
    );
}

/// Every section id whose bytes differ between two PRLs, with both sizes.
pub fn differing_sections(a: &[u8], b: &[u8]) -> Vec<(u32, usize, usize)> {
    let read = |bytes: &[u8]| -> BTreeMap<u32, Vec<u8>> {
        let mut cursor = Cursor::new(bytes.to_vec());
        let meta = read_container(&mut cursor).expect("read PRL container");
        meta.sections
            .iter()
            .map(|entry| {
                let data = read_section_data(&mut cursor, &meta, entry.section_id)
                    .expect("read section")
                    .expect("listed section");
                (entry.section_id, data)
            })
            .collect()
    };
    let (a, b) = (read(a), read(b));
    let ids: std::collections::BTreeSet<u32> = a.keys().chain(b.keys()).copied().collect();
    ids.into_iter()
        .filter(|id| a.get(id) != b.get(id))
        .map(|id| {
            (
                id,
                a.get(&id).map_or(0, Vec::len),
                b.get(&id).map_or(0, Vec::len),
            )
        })
        .collect()
}

/// Rebuild `scene` warm over a copy of `state` and cold, each with
/// `--dump-chart-hashes`, and name the dump files whose bytes differ.
fn differing_dumps(scene: &Scene, state: &Path) -> String {
    let dumps = tempfile::tempdir().expect("dump dir");
    let (warm_dump, cold_dump) = (dumps.path().join("warm"), dumps.path().join("cold"));
    let copy = copied(state);
    let (warm_arg, cold_arg) = (
        warm_dump.display().to_string(),
        cold_dump.display().to_string(),
    );
    build(
        scene,
        Cache::Warm(copy.path()),
        &["--dump-chart-hashes", &warm_arg],
    );
    build(scene, Cache::Cold, &["--dump-chart-hashes", &cold_arg]);
    let files = |dir: &Path| -> BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| {
                        (
                            entry.file_name().to_string_lossy().into_owned(),
                            std::fs::read(entry.path()).unwrap_or_default(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let (w, c) = (files(&warm_dump), files(&cold_dump));
    let names: std::collections::BTreeSet<&String> = w.keys().chain(c.keys()).collect();
    let differing: Vec<&String> = names
        .into_iter()
        .filter(|name| w.get(*name) != c.get(*name))
        .collect();
    if differing.is_empty() {
        "every dump file equal: the difference is past the chart encoders".to_owned()
    } else {
        format!("differing dump files {differing:?}")
    }
}

// ---- telemetry ----

/// A stage's (cached, fresh, total), `None` where it published no total.
pub type Counts = Option<(u64, u64, u64)>;

/// One re-tracing stage's cost causes from the summary event.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cost {
    pub lights: Vec<String>,
    pub brushes: Vec<String>,
    pub samples: u64,
    pub rays: Option<u64>,
    pub recut_faces: u64,
    pub recut_brushes: u64,
    /// Reaches the stage baked whole past the dense-change threshold, by
    /// name.
    pub baked_whole: Vec<String>,
}

impl Built {
    fn summary(&self) -> &Value {
        &self
            .events
            .iter()
            .find(|event| event.kind == Kind::BakeSummary)
            .expect("a summary event")
            .payload
    }

    /// Each stage's counts on its finish or skip event.
    pub fn stage_counts(&self) -> HashMap<String, Counts> {
        self.events
            .iter()
            .filter(|event| event.kind == Kind::BakeStage)
            .filter(|event| event.payload["transition"] != "begin")
            .map(|event| {
                let p = &event.payload;
                let counts = match (
                    p["cached"].as_u64(),
                    p["fresh"].as_u64(),
                    p["total"].as_u64(),
                ) {
                    (Some(c), Some(f), Some(t)) => Some((c, f, t)),
                    _ => None,
                };
                (p["stage"].as_str().unwrap().to_owned(), counts)
            })
            .collect()
    }

    /// Stages that computed a fresh unit.
    pub fn fresh_stages(&self) -> std::collections::BTreeSet<String> {
        self.stage_counts()
            .into_iter()
            .filter(|(_, counts)| counts.is_none_or(|(_, fresh, _)| fresh > 0))
            .map(|(stage, _)| stage)
            .collect()
    }

    /// The summary's cost causes, by stage label.
    pub fn costs(&self) -> BTreeMap<String, Cost> {
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|s| s.as_str().unwrap().to_owned())
                        .collect()
                })
                .unwrap_or_default()
        };
        self.summary()["cost_causes"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stage| {
                (
                    stage["stage"].as_str().unwrap().to_owned(),
                    Cost {
                        lights: strings(&stage["lights"]),
                        brushes: strings(&stage["brushes"]),
                        samples: stage["samples"].as_u64().unwrap(),
                        rays: stage["rays"].as_u64(),
                        recut_faces: stage["recut_faces"].as_u64().unwrap_or(0),
                        recut_brushes: stage["recut_brushes"].as_u64().unwrap_or(0),
                        baked_whole: stage["baked_whole"]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .map(|whole| whole["name"].as_str().unwrap().to_owned())
                                    .collect()
                            })
                            .unwrap_or_default(),
                    },
                )
            })
            .collect()
    }

    /// Lines of the plain logs containing `needle`.
    pub fn logged(&self, needle: &str) -> Vec<&str> {
        self.stdout
            .lines()
            .chain(self.stderr.lines())
            .filter(|line| line.contains(needle))
            .collect()
    }

    /// The Build Summary's lines, from its heading.
    pub fn summary_text(&self) -> String {
        self.stdout
            .lines()
            .skip_while(|line| *line != "Build Summary:")
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Stages whose whole section re-runs after an edit to the inputs they
/// read: the brief's exempt list, and the stages with no cache that run
/// every build.
pub const EXEMPT_OR_UNCACHED: &[&str] = &[
    "ChunkLightList",
    "Cell Visibility",
    "SDF Atlas Bake",
    "NavMesh",
    "Mover Anim Shadows",
    "Reflection Probes",
];

/// Assert `built` computed nothing fresh outside the stages a no-op build
/// of the same base computes fresh and the exempt stages: every cached
/// entry hit.
pub fn assert_costs_no_more_than_a_no_op(case: &str, built: &Built, no_op: &Built) {
    let allowed = no_op.fresh_stages();
    let extra: Vec<String> = built
        .fresh_stages()
        .into_iter()
        .filter(|stage| !allowed.contains(stage) && !EXEMPT_OR_UNCACHED.contains(&stage.as_str()))
        .collect();
    assert!(
        extra.is_empty(),
        "{case}: stages computed fresh beyond a no-op's {allowed:?}: {extra:?}\n{}",
        built.stderr
    );
    assert!(
        built.costs().is_empty(),
        "{case}: nothing re-traces: {:?}",
        built.costs()
    );
}

/// Every regular file under the cache at `state`, by path relative to it,
/// with its bytes' digest.
pub fn cache_files(state: &Path) -> BTreeMap<PathBuf, [u8; 32]> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, [u8; 32]>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if let Ok(bytes) = std::fs::read(&path) {
                out.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    *blake3::hash(&bytes).as_bytes(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    let cache = state.join("cache");
    walk(&cache, &cache, &mut out);
    out
}
