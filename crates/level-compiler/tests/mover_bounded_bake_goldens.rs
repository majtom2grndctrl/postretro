//! The closet and its two-door edit pack the parent commit's bytes: every
//! emitted section, at `low` and `high`, cold, warm over an empty cache and
//! on a full hit, on one worker and four. The goldens are the whole PRL's
//! blake3, captured from the compiler before the mover channel's bounded bake
//! (each mover finishing before the next, the payload cap, the layer cap)
//! changed any production code. A low build over a cache whose `high` entry
//! for one pose is corrupt and whose `low` entry is whole is pinned the same
//! way.
//!
//! Recapture only for a change meant to move these bytes, never to make this
//! test pass: `POSTRETRO_CAPTURE_MOVER_GOLDENS=1 cargo test -p
//! postretro-level-compiler --test mover_bounded_bake_goldens -- --nocapture`
//! prints the table instead of asserting. A mismatch prints every section's
//! digest on the branch side; the on-demand parity suite
//! (`mover_bounded_bake_parity`) names the section against a parent binary.
//!
//! See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Mover probe channel)

mod prl_build_support;

use std::collections::BTreeSet;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use postretro_level_format::{read_container, read_section_data};
use prl_build_support::{
    BuildDir, REACH_VERIFY_ENV, assert_shared_baked_root_only_read, link_dev_textures, prl_build,
    shared_baked_root,
};

const CAPTURE_ENV: &str = "POSTRETRO_CAPTURE_MOVER_GOLDENS";

/// Captured at 10df2fcb (1a66523a plus this brief's plan), before production
/// edits. One digest per (fixture, fidelity): cache mode and worker count
/// never change the bytes. Recaptured on `area-lights` for AlphaLights (id 18)
/// v5. Its version word was the only byte that moved: the closet's low build,
/// with that word patched back to 4, reproduced the original digest.
/// Recaptured on `glossy-world-reflections` for ReflectionProbes (id 54) v3
/// (six lobes, colour mip count, split fluid and world bindings): a section
/// A/B of the closet at low and high against the pre-branch compiler
/// (8dda8a34a) differed in id 54 alone.
/// Recaptured on `local-edit-warm-builds` for stable geometry identity: face
/// corners start at their least corner, closest-hit ties and patch seeds
/// follow stable ids, so the geometry and every section baked from it move.
/// Each (fixture, fidelity) still packs one PRL across cache modes and
/// worker counts. The corrupt-high row now equals the two-door `high` row:
/// the corrupted entry is the first `high` pose by key name, the new keys
/// pick another pose, and serving that one pose from `low` moves no byte.
/// Recaptured for the mover bounce memo's stage version 14 (posed sides fan
/// from their canonical corner, posed ties break by stable id): the four
/// build rows kept their digests, so no closet byte moved. The new keys
/// name another first `high` pose, and serving that one from `low` moves the
/// corrupt-high row.
/// Recaptured on `local-edit-warm-builds` for the world-fixed probe lattice
/// (probes half a step off the world origin's planes) and the closet's door
/// moved 32 units south to stay exposed against it
/// (`mover-closet.README.md` §Probe lattice): every probe moved, so every
/// section baked from probes moved with it.
/// Recaptured for the SH patch layer's stage version 4 and the id-34 volume
/// entry's versions 6 and 7, whose key every pose memo key folds: the four
/// build rows kept their digests, the new keys name another first `high`
/// pose, and serving that one from `low` moves the corrupt-high row.
/// Recaptured on `local-edit-warm-builds` for probe soft-visibility seeds
/// read from the probe's lattice coordinate, never a grid index: a section
/// A/B of the closet at low and high against the parent (377439e6a) differed
/// in id 47 (static billboard scatter) and id 50 (the streamed SH bodies,
/// which hold the seeded id-35/41/45/27 payloads) alone.
/// Recaptured on `local-edit-warm-builds` for light seed axes read from the
/// light's content, never its list position (ids 35, 41, 45, 47, 48 and id
/// 57's direct q; id 27 already seeded so and keeps its bytes), and for the
/// pose memo keyed on the whole world by stable content. The four build
/// rows moved; no section A/B against the parent was run, so the seeded
/// sections are the expected cause, not a measured one. The new pose keys
/// name another first `high` pose, and serving that one from `low` moves no
/// byte: the corrupt-high row equals the two-door `high` row again.
/// Recaptured on `local-edit-warm-builds` (Task 14c) for the order-free BSP
/// splitter (score ties break on the canonical plane, never brush or side
/// order), faces emitted in content order, and `TRACER_EPOCH` 6: the
/// closet's splits moved, so every row moved; all five passed at the parent
/// (81429ffb2). The corrupt-high row no longer equals the two-door `high`
/// row: the new keys name another first `high` pose.
/// Recaptured on `local-edit-warm-builds` (Task 18) for face extraction's
/// visible-hull origin: the least corner (`total_cmp`), never the
/// fragment's start corner, which followed the file's plane points. The
/// closet's brushes are axial and their parsed planes and corners kept
/// every bit, yet every row moved: with face extraction at the parent
/// (7e27dd119) and the rest of Task 18 applied, all five rows passed; with
/// only the quantum tie-break reverted, they still moved.
/// Recaptured on `occluder-tier-locality` for the occluder tier's grid
/// first, section counting and collapse: the closet's cells regroup (9
/// interior cells and 8 runtime portals at main, 6 and 5 after, 62 tier
/// splits undone). A section A/B of the closet at low against main's
/// compiler moved ids 15, 17, 18, 19, 22, 31, 37, 38, 39, 42, 43, 46, 49,
/// 51, 54 and 58, all keyed on cells or their face order; the SH and light
/// sections (ids 16, 21, 23, 29, 30, 32, 34, 35, 36, 40, 41, 47, 50, 52, 57,
/// 59, 60) kept their bytes.
/// Recaptured for EnvironmentVolumes (id 52) v3. The E10 base (d7d4fe907)
/// already differs from the previous pins. Across all 25 fixture, cache and
/// worker combinations, repacking E10 with section 52 restored to v2
/// reproduced the base compiler's whole-PRL digest.
/// Recaptured on `warm-build-fixed-costs` (owner-approved): stale on `main`
/// since `39e37836d` edited `mover-closet.map`, and the branch moves bytes
/// too. Faces are emitted per (brush side, interior pocket) after the
/// exterior flood, with `TRACER_EPOCH` 8. A section A/B of the closet at low
/// and high against main's compiler (cca34a6df) moved ids 16 (the same five
/// texture names in a new first-use order), 17, 19, 37, 50, 54 and 57, all
/// read from the face set or its order; every other section kept its bytes.
/// Recaptured on `warm-build-fixed-costs` for merged E17 (156fad5be): a
/// section A/B of the closet and its two-door edit, at low and high on one
/// worker and four, against 0a0c0235c moved only id 52 (EnvironmentVolumes
/// v3: the version word, then an absent `corpse_budget`'s five zero bytes
/// after the AI lead; every other id-52 byte kept). The corrupt-high row was
/// recaptured but not A/B'd.
/// Recaptured on `reflection-probe-bake-optimisation` (stable-id capture
/// ties, content-order facings, capture reach retired) merged with E26: a
/// section A/B of the closet at low and high against b162312fe moved id 54
/// alone, and the branch's id 54 is the same at low and high. The two-door
/// and corrupt-high rows were recaptured but not A/B'd.
/// Recaptured on `reflection-probe-streaming` for section 54 v4 (per-class
/// tiles, the cell relation, pool bounds and the reflection distance): a
/// section A/B of the closet at low (cold) and the corrupt-high row against
/// d1c68c7bd moved id 54 alone. The other rows were recaptured but not A/B'd.
/// Recaptured on `bake-math-determinism` for bake transcendentals through
/// `bake_math` (libm) and the cache epochs that bump with them
/// (development_guide.md §3.7), merged with `reflection-probe-streaming`:
/// the four build rows kept their digests, the same bytes a Mac compiler
/// packed before this change and a Windows one did not. The new keys name
/// another first `high` pose, and serving that one from `low` moves the
/// corrupt-high row.
/// Recaptured for SurfaceClass (id 64), a new section every map carries.
/// Every fixture, cache and worker combination, the corrupt-high row
/// included, repacked without id 64 reproduced the previous pins.
/// Recaptured on `E22--group-scoped-names` for KinematicGeometry (id 43) v9,
/// whose movers carry their own path nodes: a section A/B of all five rows
/// against 780cb3bbc moved id 43 alone.
/// Recaptured on `movement--slope-following` for NavMesh (id 36) v4 (a slope
/// per region) and the default `nav_max_slope` of 70: with id 36 alone
/// rewritten as v3 with a maximum of 45, every row reproduced its previous
/// digest, so no other byte moved.
/// Recaptured for KinematicGeometry (id 43) v10, whose mover faces each name
/// their source brush. Every fixture, cache and worker combination, the
/// corrupt-high row included, reproduced the previous pins with id 43 written
/// in v9's layout.
/// Recaptured on `living-sky` (owner-approved) for SurfaceClass (id 64) v2,
/// which adds the sky class. With its two version words, in the section and in
/// the table entry, set back to 1 and `TRACER_EPOCH` back to 9, every row
/// reproduced the previous pins, so no other byte moved. The epoch matters to
/// the corrupt-high row alone: it changes the keys, which name another first
/// `high` pose to serve from `low`.
fn golden(fixture: &str, fidelity: &str) -> &'static str {
    match (fixture, fidelity) {
        ("closet", "low") => "6b6f21d1332e840365417a23f97a4bb1d4b9921bcb37a346bb8a0f830c9fb616",
        ("closet", "high") => "aee9edccd2f5ef0be455376807f918389a4316fe85ad0576ed27e756f9b844ae",
        ("closet-two-doors", "low") => {
            "bdf1bf5aad8604e8e87942ba7c1efce9d3af023abca978f06030527bb349db70"
        }
        ("closet-two-doors", "high") => {
            "ba9598272adf7fb17d902c0ddb0c44b485bcb51266c8a87287c28e51f3f661e1"
        }
        ("closet-two-doors-corrupt-high", "low") => {
            "ea1f4919e29542d7cfc85d91dcb7c29d62c31413abe8c3d79f6faae418647f23"
        }
        _ => panic!("no golden for {fixture} at {fidelity}"),
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn closet() -> String {
    std::fs::read_to_string(workspace_root().join("content/dev/maps/mover-closet.map"))
        .expect("read mover-closet.map")
}

/// A second door, `closet_door_b`, the first's copy on its path: two mover
/// jobs.
fn two_doors(text: String) -> String {
    let start = text
        .find("{\n\"classname\" \"kinematic_mover\"")
        .expect("the door");
    let end = start
        + text[start..]
            .find("\n{\n\"classname\" \"kinematic_waypoint\"")
            .expect("its waypoints")
        + 1;
    let door = text[start..end].replace("\"name\" \"closet_door\"", "\"name\" \"closet_door_b\"");
    format!("{}{door}{}", &text[..end], &text[end..])
}

#[derive(Clone, Copy)]
enum Cache<'a> {
    Cold,
    Warm(&'a Path),
}

struct Built {
    _dir: BuildDir,
    prl: PathBuf,
    logs: String,
}

fn build(map: &str, fidelity: &str, cache: Cache<'_>, jobs: u32) -> Built {
    let dir = BuildDir::temp();
    let maps = dir.path().join("maps");
    std::fs::create_dir_all(&maps).expect("create maps directory");
    link_dev_textures(dir.path());
    let input = maps.join("closet.map");
    std::fs::write(&input, map).expect("write map");
    let prl = dir.path().join("closet.prl");
    let mut command: Command = prl_build();
    command
        .env("RUST_LOG", "info")
        .arg(&input)
        .arg("-o")
        .arg(&prl)
        .args(["--no-tui", "--jobs", &jobs.to_string()])
        .args(["--bake-fidelity", fidelity])
        .arg("--baked-root")
        .arg(shared_baked_root(map));
    match cache {
        Cache::Cold => {
            command.arg("--no-cache");
        }
        Cache::Warm(cache) => {
            command
                .env(REACH_VERIFY_ENV, "0")
                .arg("--cache-dir")
                .arg(cache);
        }
    }
    let output = command.output().expect("spawn prl-build");
    assert_shared_baked_root_only_read();
    let logs = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "prl-build failed\n{logs}");
    Built {
        _dir: dir,
        prl,
        logs,
    }
}

fn digest(built: &Built) -> String {
    blake3::hash(&std::fs::read(&built.prl).expect("read PRL"))
        .to_hex()
        .to_string()
}

/// Every section's digest, by id, for a mismatch message.
fn section_digests(built: &Built) -> String {
    let bytes = std::fs::read(&built.prl).expect("read PRL");
    let mut cursor = Cursor::new(bytes.as_slice());
    let meta = read_container(&mut cursor).expect("read container");
    meta.sections
        .iter()
        .map(|entry| {
            let data = read_section_data(&mut cursor, &meta, entry.section_id)
                .expect("read section")
                .expect("listed section");
            format!(
                "  id {:>3}: {}",
                entry.section_id,
                blake3::hash(&data).to_hex()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Assert `built` matches its golden, or print it in capture mode.
fn check(
    fixture: &str,
    fidelity: &str,
    what: &str,
    built: &Built,
    captured: &Mutex<BTreeSet<String>>,
) {
    let digest = digest(built);
    if std::env::var_os(CAPTURE_ENV).is_some() {
        let row = format!("(\"{fixture}\", \"{fidelity}\") => \"{digest}\",");
        let mut captured = captured.lock().unwrap_or_else(PoisonError::into_inner);
        if captured.insert(row.clone()) {
            eprintln!("{row}");
        }
        return;
    }
    assert_eq!(
        digest,
        golden(fixture, fidelity),
        "{fixture} at {fidelity}, {what}: the PRL differs from the parent's\n{}",
        section_digests(built)
    );
}

/// One fixture baked at one fidelity and worker count: cold, warm over an
/// empty cache, then a full hit on what the warm build left.
struct Chain<'a> {
    fixture: &'a str,
    map: &'a str,
    fidelity: &'static str,
    jobs: u32,
}

impl Chain<'_> {
    fn label(&self) -> String {
        format!("{} at {} x{}", self.fixture, self.fidelity, self.jobs)
    }

    fn run(&self, captured: &Mutex<BTreeSet<String>>) {
        let &Self {
            fixture,
            map,
            fidelity,
            jobs,
        } = self;
        let cold = build(map, fidelity, Cache::Cold, jobs);
        check(fixture, fidelity, &format!("cold x{jobs}"), &cold, captured);
        let cache = tempfile::tempdir().expect("cache");
        let empty = build(map, fidelity, Cache::Warm(cache.path()), jobs);
        check(
            fixture,
            fidelity,
            &format!("warm empty x{jobs}"),
            &empty,
            captured,
        );
        let hit = build(map, fidelity, Cache::Warm(cache.path()), jobs);
        assert!(
            hit.logs.contains("mover_probe_bounce hit ("),
            "{fixture} {fidelity} x{jobs}: a full hit\n{}",
            hit.logs
        );
        check(
            fixture,
            fidelity,
            &format!("full hit x{jobs}"),
            &hit,
            captured,
        );
    }
}

/// Chains run at once: one bake of these fixtures peaks near 310 MB of
/// resident memory, so four stay well inside a 16 GB machine.
const MAX_PARALLEL_CHAINS: usize = 4;

// Every cache mode and worker count packs one PRL per fixture and fidelity,
// the parent's. The chains share no cache, so they run in parallel; each
// runs to its own first failure, and the test names every chain that failed.
#[test]
fn mover_sections_match_parent_goldens() {
    let fixtures = [
        ("closet-two-doors", two_doors(closet())),
        ("closet", closet()),
    ];
    // Slowest first, so no long chain is left to run alone at the end.
    let mut chains = Vec::new();
    for fidelity in ["high", "low"] {
        for (fixture, map) in &fixtures {
            for jobs in [1, 4] {
                chains.push(Chain {
                    fixture,
                    map,
                    fidelity,
                    jobs,
                });
            }
        }
    }
    let captured = Mutex::new(BTreeSet::new());
    let failures = Mutex::new(Vec::new());
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism()
        .map_or(1, |cores| cores.get())
        .min(MAX_PARALLEL_CHAINS);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(chain) = chains.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Err(panic) = catch_unwind(AssertUnwindSafe(|| chain.run(&captured))) else {
                        continue;
                    };
                    let message = panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("a panic without a message");
                    failures
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(format!("{}: {message}", chain.label()));
                }
            });
        }
    });
    let failures = failures
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    assert!(
        failures.is_empty(),
        "{} of {} chains failed:\n{}",
        failures.len(),
        chains.len(),
        failures.join("\n")
    );
}

/// The stage cache's entry files under `dir`.
fn entries(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .expect("read cache dir")
        .map(|entry| {
            entry
                .expect("cache entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.len() == 64 && name.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .collect()
}

fn copy_entries(from: &Path, to: &Path) {
    for name in entries(from) {
        std::fs::copy(from.join(&name), to.join(&name)).expect("copy cache entry");
    }
}

// At `low`, warm over a cache holding both fidelities' entries, where one
// `high` pose entry is corrupt and its `low` entry whole: the lookup serves
// that pose from `low` and the others from `high`. The parent's bytes on the
// same cache (M5).
#[test]
fn a_corrupt_high_entry_serves_low_as_the_parent_did() {
    let map = two_doors(closet());
    let low = tempfile::tempdir().expect("low cache");
    build(&map, "low", Cache::Warm(low.path()), 4);
    let high = tempfile::tempdir().expect("high cache");
    build(&map, "high", Cache::Warm(high.path()), 4);
    // Only the bounce memo keys on fidelity: the entries a `high` build
    // writes and a `low` one does not are its `high` poses.
    let high_poses: Vec<String> = entries(high.path())
        .difference(&entries(low.path()))
        .cloned()
        .collect();
    assert!(!high_poses.is_empty(), "the high build writes high poses");
    let merged = tempfile::tempdir().expect("merged cache");
    copy_entries(low.path(), merged.path());
    copy_entries(high.path(), merged.path());
    let corrupt = merged.path().join(&high_poses[0]);
    let mut bytes = std::fs::read(&corrupt).expect("read entry");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&corrupt, bytes).expect("corrupt entry");

    let built = build(&map, "low", Cache::Warm(merged.path()), 4);
    assert!(
        built.logs.contains(&high_poses[0]) && built.logs.contains("hash mismatch"),
        "the corrupt entry is read and refused\n{}",
        built.logs
    );
    check(
        "closet-two-doors-corrupt-high",
        "low",
        "warm, one high entry corrupt",
        &built,
        &Mutex::default(),
    );
}
