// SH ray records across chains of builds: two edits built in turn (RW-1) or together
// (RW-14) re-trace exactly what the independent oracle names, keyed by stable sample
// identity; and the consumer halves of the sweep-order rows: another map's build evicting
// this map's records (RW-19), orphaned chunks of earlier edits (RW-20), and another map's
// younger orphans (RW-21). Every warm build equals its cold build, id 34 and id 59 alike.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality, Eviction)

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use glam::Vec3;

use super::patches::PatchSet;
use super::ray_record::{RetraceReason, SampleKind};
use super::ray_record_test_fixtures::*;
use super::test_scene::Scene;
use crate::cache::StageCache;
use crate::map_data::MapLight;

/// A ray named by its sample's stable identity (a patch's centroid,
/// normal and seed; a probe's lattice coordinate) and its fixed index, so
/// re-trace sets from builds of different geometry compare.
type StableRay = (SampleKind, String, u32);

fn stable(scene: &Scene, lights: &[MapLight], rays: &BTreeSet<RayId>) -> BTreeSet<StableRay> {
    let patches = PatchSet::build(&scene.geometry);
    let grid = layout(scene, lights);
    rays.iter()
        .map(|&(kind, sample, ray)| {
            let key = match kind {
                SampleKind::Patch => {
                    let patch = &patches.patches()[sample as usize];
                    format!(
                        "{:?} {:?} {}",
                        patch.centroid.to_array().map(f32::to_bits),
                        patch.normal.to_array().map(f32::to_bits),
                        patch.seed
                    )
                }
                SampleKind::Probe => format!("{:?}", grid.lattice_coord(sample as usize)),
            };
            (kind, key, ray)
        })
        .collect()
}

/// A second crate-like face at the room's far end: an edit apart from the
/// crate's.
fn shelf(y: f32) -> Vec<Vec3> {
    floor(6.0, 4.0, 1.0, 1.0, y)
}

// W15 (RW-1). Two local edits, each built warm in turn: the second build
// re-traces exactly the rays its own edit reaches against the first
// edit's build (the oracle over that pair), not the first edit's again,
// and equals a cold build of the twice-edited map.
#[test]
fn a_second_chained_edit_retraces_only_what_its_own_edit_reaches() {
    let lights = lights();
    let base = room(1.0, &[], &[shelf(0.6)]);
    let once = room(1.3, &[], &[shelf(0.6)]);
    let twice = room(1.3, &[], &[shelf(0.9)]);
    let dir = tempfile::tempdir().expect("cache dir");
    let open = || StageCache::new(dir.path()).unwrap();
    warm_equals_cold(&base, &lights, &open(), "base");
    let first = warm_equals_cold(&once, &lights, &open(), "first edit");
    assert_retraces_exactly_the_oracle(&base, &once, &lights, &first, "first edit");
    let second = warm_equals_cold(&twice, &lights, &open(), "second edit");
    let own = assert_retraces_exactly_the_oracle(&once, &twice, &lights, &second, "second edit");
    let first_again = oracle(&base, &once, &lights);
    let reached = stable(&twice, &lights, &own);
    assert!(
        !stable(&once, &lights, &first_again).is_subset(&reached),
        "the second build does not re-trace the first edit's set again"
    );
}

// W16 (RW-14). Two edits in different places between builds re-trace
// exactly the union of the two edits' re-trace sets, each taken alone
// against the same baseline, matched by stable sample identity; the build
// equals cold.
#[test]
fn two_edits_in_one_build_retrace_exactly_the_union_of_their_sets() {
    let lights = lights();
    let base = room(1.0, &[], &[shelf(0.6)]);
    let crate_only = room(1.3, &[], &[shelf(0.6)]);
    let shelf_only = room(1.0, &[], &[shelf(0.9)]);
    let both = room(1.3, &[], &[shelf(0.9)]);
    let seeded = tempfile::tempdir().expect("cache dir");
    warm_equals_cold(
        &base,
        &lights,
        &StageCache::new(seeded.path()).unwrap(),
        "base",
    );
    let records = warm_equals_cold(
        &both,
        &lights,
        &StageCache::new(copy_cache(seeded.path()).path()).unwrap(),
        "both edits",
    );
    let traced = assert_retraces_exactly_the_oracle(&base, &both, &lights, &records, "both");
    let union: BTreeSet<StableRay> =
        stable(&crate_only, &lights, &oracle(&base, &crate_only, &lights))
            .union(&stable(
                &shelf_only,
                &lights,
                &oracle(&base, &shelf_only, &lights),
            ))
            .cloned()
            .collect();
    let crate_set = stable(&crate_only, &lights, &oracle(&base, &crate_only, &lights));
    let shelf_set = stable(&shelf_only, &lights, &oracle(&base, &shelf_only, &lights));
    assert!(!crate_set.is_empty() && !shelf_set.is_empty());
    assert_eq!(stable(&both, &lights, &traced), union, "the union");
}

/// The digests of the chunks `map`'s newest manifest in `cache_dir`
/// references.
fn referenced(cache_dir: &Path, map: &Path) -> HashSet<[u8; 32]> {
    newest_manifest(&StageCache::open_for_build(cache_dir, map, u64::MAX).unwrap())
        .chunks
        .iter()
        .map(|chunk| chunk.digest)
        .collect()
}

/// Every record chunk file in `cache_dir`, by digest, with its size.
fn chunk_files(cache_dir: &Path) -> Vec<([u8; 32], u64)> {
    std::fs::read_dir(cache_dir.join("ray-records").join("chunks"))
        .map(|files| {
            files
                .flatten()
                .filter_map(|file| {
                    let name = file.file_name().to_string_lossy().into_owned();
                    let bytes: Vec<u8> = (0..name.len())
                        .step_by(2)
                        .map(|at| u8::from_str_radix(&name[at..at + 2], 16).ok())
                        .collect::<Option<_>>()?;
                    let digest: [u8; 32] = bytes.try_into().ok()?;
                    Some((digest, file.metadata().ok()?.len()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The bytes a start-of-build sweep counts: entries, chunks and manifests'
/// reference lists.
fn swept_total(cache_dir: &Path) -> u64 {
    let sizes = |dir: std::path::PathBuf| -> u64 {
        std::fs::read_dir(dir)
            .map(|files| {
                files
                    .flatten()
                    .filter(|file| file.path().is_file())
                    .map(|file| file.metadata().unwrap().len())
                    .sum()
            })
            .unwrap_or(0)
    };
    sizes(cache_dir.to_path_buf())
        + sizes(cache_dir.join("ray-records").join("chunks"))
        + sizes(cache_dir.join("ray-records").join("refs"))
}

fn retraced_outside(records: &super::ray_record::RayRecordLocality, reason: RetraceReason) -> u64 {
    records.patch.traced_for(reason) + records.probe.traced_for(reason)
}

// F10 (RW-19), consumer half. Building another map at a budget too small
// for this map's records evicts them, though its entries stay spared: this
// map's next no-op traces nothing, its next edit traces SH whole and its
// Build Summary names the eviction, and the edit after that is local
// again. Each build equals cold.
#[test]
fn another_maps_eviction_costs_one_whole_trace_then_local_again() {
    let lights = lights();
    let root = tempfile::tempdir().expect("root");
    let (a, b) = (
        map_file(root.path(), "rw19-a.map"),
        map_file(root.path(), "rw19-b.map"),
    );
    let cache_dir = root.path().join("cache");
    let base = room(1.0, &[], &[]);
    recorded_build(&cache_dir, &a, u64::MAX, &base, &lights, "A base");
    let a_chunks = referenced(&cache_dir, &a);
    assert!(!a_chunks.is_empty());
    let other = room(1.0, &[floor(-4.0, 0.0, 2.0, 2.0, 0.0)], &[]);
    recorded_build(&cache_dir, &b, 0, &other, &lights, "B at budget zero");
    assert!(
        chunk_files(&cache_dir)
            .iter()
            .all(|(digest, _)| !a_chunks.contains(digest)),
        "B's sweep took every chunk of A's"
    );

    let (no_op, lines) = recorded_build(&cache_dir, &a, u64::MAX, &base, &lights, "A no-op");
    assert_eq!(traced_total(&no_op), 0, "a no-op traces nothing: {no_op:?}");
    assert!(
        !lines.iter().any(|line| line.contains("evicted")),
        "{lines:?}"
    );

    let edited = room(1.3, &[], &[]);
    let (whole, lines) = recorded_build(&cache_dir, &a, u64::MAX, &edited, &lights, "A edit");
    assert!(whole.eviction.whole(), "{:?}", whole.eviction);
    assert!(
        lines.contains(
            &"  SH traced whole because the cache sweep evicted this map's ray records".to_string()
        ),
        "{lines:?}"
    );

    let again = room(1.15, &[], &[]);
    let (local, lines) = recorded_build(&cache_dir, &a, u64::MAX, &again, &lights, "A again");
    assert_retraces_exactly_the_oracle(&edited, &again, &lights, &local, "local again");
    assert!(
        !lines.iter().any(|line| line.contains("evicted")),
        "{lines:?}"
    );
}

// F11 (RW-20), consumer half. Three warm edits leave orphaned record
// chunks; a start-of-build sweep that must reclaim half of what they hold
// evicts no chunk the newest manifest references, and the next edit is
// local (exactly the oracle's set, nothing traced for an eviction) and
// equals cold.
#[test]
fn a_sweep_of_orphaned_chunks_leaves_the_next_edit_local() {
    let lights = lights();
    let root = tempfile::tempdir().expect("root");
    let map = map_file(root.path(), "rw20.map");
    let cache_dir = root.path().join("cache");
    let heights = [1.0, 1.1, 1.2, 1.3];
    for (step, &y) in heights.iter().enumerate() {
        recorded_build(
            &cache_dir,
            &map,
            u64::MAX,
            &room(y, &[], &[]),
            &lights,
            &format!("edit {step}"),
        );
    }
    let newest = referenced(&cache_dir, &map);
    let orphan_bytes: u64 = chunk_files(&cache_dir)
        .iter()
        .filter(|(digest, _)| !newest.contains(digest))
        .map(|(_, size)| size)
        .sum();
    assert!(orphan_bytes > 0, "earlier edits left orphaned chunks");
    let budget = swept_total(&cache_dir) - orphan_bytes / 2;

    let swept = StageCache::open_for_build(&cache_dir, &map, budget).unwrap();
    let survivors: HashSet<[u8; 32]> = chunk_files(&cache_dir).iter().map(|(d, _)| *d).collect();
    assert!(
        newest.is_subset(&survivors),
        "no chunk the newest manifest references was evicted"
    );
    assert!(
        swept_total(&cache_dir) <= budget,
        "the sweep reclaimed what it had to"
    );
    drop(swept);
    let next = room(1.4, &[], &[]);
    let (records, lines) = recorded_build(&cache_dir, &map, u64::MAX, &next, &lights, "next");
    assert_eq!(records.eviction.evicted_rays, 0, "{:?}", records.eviction);
    assert_eq!(retraced_outside(&records, RetraceReason::ChunkLost), 0);
    assert_retraces_exactly_the_oracle(&room(1.3, &[], &[]), &next, &lights, &records, "next");
    assert!(
        !lines.iter().any(|line| line.contains("evicted")),
        "{lines:?}"
    );
}

// F12 (RW-21), consumer half. Map A's warm edit, then map B's base and
// two warm edits, leave B's orphaned chunks and entries younger than A's
// referenced chunks. A sweep that must reclaim more than A's orphaned
// chunks hold evicts no chunk A's newest manifest references; A's next
// edit is local and equals cold.
#[test]
fn another_maps_younger_orphans_go_before_this_maps_referenced_chunks() {
    let lights = lights();
    let root = tempfile::tempdir().expect("root");
    let (a, b) = (
        map_file(root.path(), "rw21-a.map"),
        map_file(root.path(), "rw21-b.map"),
    );
    let cache_dir = root.path().join("cache");
    recorded_build(
        &cache_dir,
        &a,
        u64::MAX,
        &room(1.0, &[], &[]),
        &lights,
        "A base",
    );
    let a_base = chunk_files(&cache_dir);
    recorded_build(
        &cache_dir,
        &a,
        u64::MAX,
        &room(1.3, &[], &[]),
        &lights,
        "A edit",
    );
    let a_newest = referenced(&cache_dir, &a);
    let a_orphans: u64 = a_base
        .iter()
        .filter(|(digest, _)| !a_newest.contains(digest))
        .map(|(_, size)| size)
        .sum();
    let far = |y: f32| room(1.0, &[floor(-4.0, 0.0, 2.0, 2.0, y)], &[]);
    for (step, y) in [0.0, 0.2, 0.4].into_iter().enumerate() {
        recorded_build(
            &cache_dir,
            &b,
            u64::MAX,
            &far(y),
            &lights,
            &format!("B {step}"),
        );
    }
    let budget = swept_total(&cache_dir) - (a_orphans + 1);

    let next = room(1.15, &[], &[]);
    let swept = StageCache::open_for_build(&cache_dir, &a, budget).unwrap();
    let survivors: HashSet<[u8; 32]> = chunk_files(&cache_dir).iter().map(|(d, _)| *d).collect();
    assert!(
        a_newest.is_subset(&survivors),
        "no chunk A's newest manifest references was evicted"
    );
    assert!(
        swept_total(&cache_dir) <= budget,
        "the sweep reclaimed what it had to"
    );
    drop(swept);
    let (records, lines) = recorded_build(&cache_dir, &a, u64::MAX, &next, &lights, "A next edit");
    assert_eq!(records.eviction.evicted_rays, 0, "{:?}", records.eviction);
    assert_retraces_exactly_the_oracle(&room(1.3, &[], &[]), &next, &lights, &records, "A next");
    assert!(
        !lines.iter().any(|line| line.contains("evicted")),
        "{lines:?}"
    );
}
