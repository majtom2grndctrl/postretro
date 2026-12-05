// The SH ray-chunk memo (S2–S7, X2): per pass and per chunk, hits where the records and the
// source their faces hold stand, misses where either moves, each build equal to cold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// The fixture stacks three 12 × 4 m plates: a floor A at y 0 facing up, a
// plate B at y 4 facing down and a plate C at y 12 facing down, each its
// own row of 4 m patch buckets. L1 sits just over A with a reach that lights
// A alone; L2 sits just over B, lighting only B's back. A gathers from B's
// front, B from A, C from B's back; nothing else meets a ray, so the bounce
// that each pass reads on each plate follows by hand.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use glam::Vec3;
use log::Level;
use postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES;
use postretro_test_log_capture::LogCapture;

use super::bounce::{BOUNCE_RAYS_PER_PATCH, DEFAULT_BOUNCE_FILL, LATER_BOUNCE_COUNT};
use super::patches::PatchSet;
use super::ray_record::{
    ChunkPass, RetraceReason, SH_RAY_CHUNK_STAGE_ID, patch_bucket, probe_brick,
    truncated_triangle_id,
};
use super::ray_record_test_fixtures::{copy_cache, floor, geometry_of, map_file, recorded_build};
use super::test_scene::{Scene, point};
use super::{
    RayRecordLocality, SH_BASE_VOLUME_STAGE_ID, ShBase, ShBaseCache, bake_sh_base_with_movers,
    plan_sh_base,
};
use crate::bake_control::BakeControl;
use crate::bake_counters::{BakeCounts, counted};
use crate::cache::{CacheKey, StageCache};
use crate::digest::{GeometryDigests, GeometryState};
use crate::geometry::{StableFaceId, StableTriangleId};
use crate::map_data::MapLight;
use crate::mover_probe_channel::MoverBounceRequest;
use crate::sh_bake::{
    ProbeGridLayout, RAYS_PER_PROBE, ShConfig, animation_table_bytes, probe_grid_layout,
    static_light_refs,
};
use crate::texel_footprint::NO_EMBEDDED_EMITTERS;

const SPACING: f32 = 1.0;
/// Plate heights: A, B, C.
const A_Y: f32 = 0.0;
const B_Y: f32 = 4.0;
const C_Y: f32 = 12.0;
/// The brush an edit places between B and C, across C's rays.
const D_Y: f32 = 9.0;

/// A 12 × 4 m quad at height `y` facing down.
fn ceiling(y: f32) -> Vec<Vec3> {
    let mut quad = floor(0.0, 0.0, 12.0, 4.0, y);
    quad.reverse();
    quad
}

fn stack_polygons(brush: bool) -> Vec<Vec<Vec3>> {
    let mut polygons = vec![floor(0.0, 0.0, 12.0, 4.0, A_Y), ceiling(B_Y), ceiling(C_Y)];
    if brush {
        polygons.push(floor(1.5, 1.5, 1.0, 1.0, D_Y));
    }
    polygons
}

fn stack(brush: bool) -> Scene {
    Scene::of(geometry_of(&stack_polygons(brush)))
}

/// L1 over A, L2 over B's back.
fn lights() -> Vec<MapLight> {
    vec![
        point([2.0, 0.5, 2.0], 0.2, 1.5),
        point([2.0, f64::from(B_Y) + 0.5, 2.0], 0.2, 1.0),
    ]
}

/// `lights` with light `index` tinted.
fn tinted(lights: &[MapLight], index: usize, green: f32) -> Vec<MapLight> {
    let mut lights = lights.to_vec();
    lights[index].color[1] = green;
    lights
}

/// The production SH base bake at `spacing` keeping `tile_cap` tiles,
/// logging the depth-tile line as the pipeline does.
fn bake_at(
    scene: &Scene,
    lights: &[MapLight],
    cache: Option<&StageCache>,
    spacing: f32,
    tile_cap: u32,
) -> (ShBase, RayRecordLocality) {
    scene.with_ctx(lights, |ctx| {
        let (handoff, _) = plan_sh_base(
            &scene.geometry,
            &static_light_refs(ctx),
            animation_table_bytes(ctx.animated_lights, ctx.total_light_count),
            spacing,
            DEFAULT_BOUNCE_FILL,
            u64::MAX,
        )
        .expect("priced");
        let digests = cache.map(|_| {
            GeometryDigests::of(ctx.geometry, GeometryState::PreAtlas).expect("geometry digests")
        });
        let (base, outcome) = bake_sh_base_with_movers(
            ctx,
            &ShConfig {
                probe_spacing: spacing,
            },
            &crate::sh_bake::probe_grid_layout(
                ctx,
                &ShConfig {
                    probe_spacing: spacing,
                },
            ),
            handoff,
            &NO_EMBEDDED_EMITTERS,
            ShBaseCache::of(cache, digests.as_ref()),
            &BakeControl::unrestricted(),
            tile_cap,
            &MoverBounceRequest::default(),
        );
        base.depth_tiles.log(tile_cap);
        (base, outcome.ray_records)
    })
}

fn bake(
    scene: &Scene,
    lights: &[MapLight],
    cache: Option<&StageCache>,
) -> (ShBase, RayRecordLocality) {
    bake_at(scene, lights, cache, SPACING, MAX_PROBE_DEPTH_TILES)
}

/// [`bake`] on a pool of four, with what it spent.
fn bake_counted(
    scene: &Scene,
    lights: &[MapLight],
    cache: &StageCache,
) -> ((ShBase, RayRecordLocality), BakeCounts) {
    counted(4, || bake(scene, lights, Some(cache)))
}

fn assert_equals_cold(warm: &ShBase, scene: &Scene, lights: &[MapLight], case: &str) {
    assert_equals_cold_at(warm, scene, lights, SPACING, MAX_PROBE_DEPTH_TILES, case);
}

fn assert_equals_cold_at(
    warm: &ShBase,
    scene: &Scene,
    lights: &[MapLight],
    spacing: f32,
    tile_cap: u32,
    case: &str,
) {
    let (cold, _) = bake_at(scene, lights, None, spacing, tile_cap);
    assert_eq!(warm.section, cold.section, "{case}: id 34 equals cold");
    assert_eq!(
        warm.depth_tiles, cold.depth_tiles,
        "{case}: id 59 equals cold"
    );
}

fn open(dir: &Path) -> StageCache {
    StageCache::new(dir).expect("cache")
}

/// Seed a cache with a cold build of `lights` over `scene`.
fn seeded(scene: &Scene, lights: &[MapLight]) -> (tempfile::TempDir, StageCache) {
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = open(dir.path());
    let (_, records) = bake(scene, lights, Some(&cache));
    let report = &records.chunks;
    for pass in passes() {
        assert_eq!(
            report.pass(pass).hits,
            0,
            "a cold build serves nothing: {pass:?}"
        );
    }
    (dir, cache)
}

fn passes() -> impl Iterator<Item = ChunkPass> {
    (0..LATER_BOUNCE_COUNT)
        .map(ChunkPass::LaterBounce)
        .chain([ChunkPass::ProbeGather])
}

/// The y row of the patch buckets a plate at `y` fills.
fn bucket_row(y: f32) -> i32 {
    patch_bucket(Vec3::new(0.5, y, 0.5))[1]
}

/// Each (pass, patch bucket row) → hit, every bucket of the row agreeing;
/// panics on a row whose buckets disagree.
fn patch_rows(records: &RayRecordLocality) -> BTreeMap<(ChunkPass, i32), bool> {
    let mut rows: BTreeMap<(ChunkPass, i32), bool> = BTreeMap::new();
    for &(pass, coord, hit) in &records.chunks.outcomes {
        if pass == ChunkPass::ProbeGather {
            continue;
        }
        if let Some(&seen) = rows.get(&(pass, coord[1])) {
            assert_eq!(seen, hit, "{pass:?} row {}: buckets disagree", coord[1]);
        }
        rows.insert((pass, coord[1]), hit);
    }
    rows
}

/// The patch bucket rows as each later bounce met them, in the stack's
/// row order (A, B, C, and D where present).
fn row_pattern(records: &RayRecordLocality, rows: &[f32]) -> Vec<Vec<bool>> {
    let met = patch_rows(records);
    (0..LATER_BOUNCE_COUNT)
        .map(|bounce| {
            rows.iter()
                .map(|&y| {
                    *met.get(&(ChunkPass::LaterBounce(bounce), bucket_row(y)))
                        .unwrap_or_else(|| panic!("bounce {bounce} met no row at y {y}: {met:?}"))
                })
                .collect()
        })
        .collect()
}

/// The probe brick at lattice `(x, y, z)`'s gather outcome.
fn brick_outcome(records: &RayRecordLocality, layout: &ProbeGridLayout, probe: [f32; 3]) -> bool {
    let index = (0..layout.total_probes())
        .find(|&p| {
            let at = layout.probe_positions[p];
            (at.x as f32 - probe[0]).abs() < 1e-3
                && (at.y as f32 - probe[1]).abs() < 1e-3
                && (at.z as f32 - probe[2]).abs() < 1e-3
        })
        .unwrap_or_else(|| panic!("no probe at {probe:?}"));
    let brick = probe_brick(layout.lattice_coord(index));
    records
        .chunks
        .outcomes
        .iter()
        .find(|&&(pass, coord, _)| pass == ChunkPass::ProbeGather && coord == brick)
        .unwrap_or_else(|| panic!("brick {brick:?} has no outcome"))
        .2
}

fn layout_of(scene: &Scene, lights: &[MapLight], spacing: f32) -> ProbeGridLayout {
    scene.with_ctx(lights, |ctx| {
        probe_grid_layout(
            ctx,
            &ShConfig {
                probe_spacing: spacing,
            },
        )
    })
}

/// Probes inside the plates' footprint: under A, between A and B, between
/// B and the brush's height, above the brush below C, and over C. A brick
/// reads both sides of the final sum on each face its rays meet, so one
/// below A reads A alone, one over C reads C alone.
const UNDER_A: [f32; 3] = [1.5, -1.5, 1.5];
const BELOW_B: [f32; 3] = [1.5, 1.5, 1.5];
const OVER_B: [f32; 3] = [1.5, 5.5, 1.5];
const UNDER_C: [f32; 3] = [1.5, 10.5, 1.5];
const OVER_C: [f32; 3] = [1.5, 12.5, 1.5];

fn patch_rays(scene: &Scene) -> u64 {
    PatchSet::build(&scene.geometry).len() as u64 * u64::from(BOUNCE_RAYS_PER_PATCH)
}

fn probe_rays(scene: &Scene, lights: &[MapLight]) -> u64 {
    layout_of(scene, lights, SPACING)
        .validity
        .iter()
        .filter(|&&v| v != 0)
        .count() as u64
        * u64::from(RAYS_PER_PROBE)
}

fn traced(records: &RayRecordLocality) -> u64 {
    records.patch.traced.iter().sum::<u64>() + records.probe.traced.iter().sum::<u64>()
}

// S2. With the gathered-volume entry gone and nothing else changed, every
// ray chunk hits in every pass and the probe gather, no recorded ray
// re-evaluates or traces, and every ray is served by the memo. Equal cold.
#[test]
fn with_the_volume_entry_gone_every_chunk_hits_and_no_recorded_ray_reevaluates() {
    let scene = stack(false);
    let lights = lights();
    let (dir, seeding) = seeded(&scene, &lights);
    let volumes = seeding.test_written_entries(SH_BASE_VOLUME_STAGE_ID);
    assert_eq!(volumes.len(), 1, "the seed filed one volume");
    let copy = copy_cache(dir.path());
    std::fs::remove_file(copy.path().join(&volumes[0])).expect("the volume entry");

    let cache = open(copy.path());
    let ((warm, records), counts) = bake_counted(&scene, &lights, &cache);
    assert!(!records.chunks.outcomes.is_empty());
    let missed: Vec<_> = records
        .chunks
        .outcomes
        .iter()
        .filter(|(.., hit)| !hit)
        .collect();
    assert!(missed.is_empty(), "every chunk hits: {missed:?}");
    for pass in passes() {
        assert!(records.chunks.pass(pass).hits > 0, "{pass:?} met chunks");
    }
    assert_eq!(counts.record_resolves, 0, "no recorded ray re-evaluates");
    assert_eq!(counts.bounce_rays + counts.gather_rays, 0, "no ray traces");
    assert_eq!(records.patch.served, patch_rays(&scene));
    assert_eq!(records.probe.served, probe_rays(&scene, &lights));
    assert_eq!(records.patch.reevaluated + records.probe.reevaluated, 0);
    assert_eq!(records.chunks.entries_written, 0, "nothing re-filed");
    assert_equals_cold(&warm, &scene, &lights, "volume entry gone");
}

// S2, S3 (P24) and S7 (P28). Tinting L1 changes bounce one on A alone. Each
// pass re-evaluates exactly the chunks whose read faces' source changed:
// A's and C's buckets read none of A in the first later bounce and hit
// there, then miss in the second, where B's front (gathered from A)
// changed; B's buckets read A and miss first, then hit where A's front
// stands. The pattern alternates. The gather reads both sides of the final
// sum: bricks reading A or B miss; the brick over C, reading C alone,
// whose sum the edit leaves unchanged, hits. Each hit-then-miss bucket
// re-evaluates from its records and traces nothing.
#[test]
fn a_light_edit_reevaluates_exactly_the_chunks_whose_read_source_changed() {
    let scene = stack(false);
    let lights = lights();
    let (dir, _) = seeded(&scene, &lights);
    let copy = copy_cache(dir.path());
    let cache = open(copy.path());
    let edit = tinted(&lights, 0, 0.3);
    let ((warm, records), counts) = bake_counted(&scene, &edit, &cache);
    let (hit, miss) = (true, false);
    assert_eq!(
        row_pattern(&records, &[A_Y, B_Y, C_Y]),
        vec![
            vec![hit, miss, hit],
            vec![miss, hit, miss],
            vec![hit, miss, hit],
            vec![miss, hit, miss],
        ],
        "rows A, B, C per later bounce"
    );
    let layout = layout_of(&scene, &edit, SPACING);
    assert!(
        !brick_outcome(&records, &layout, BELOW_B),
        "A and B changed"
    );
    assert!(
        !brick_outcome(&records, &layout, OVER_B),
        "B's front changed"
    );
    assert!(brick_outcome(&records, &layout, OVER_C), "C stands");
    // P28: no ray traces, as unrecorded or otherwise; the buckets that hit
    // at the first bounce and miss later re-evaluate from their records.
    assert_eq!(
        traced(&records),
        0,
        "{:?} {:?}",
        records.patch,
        records.probe
    );
    assert_eq!(counts.bounce_rays + counts.gather_rays, 0);
    assert_eq!(
        records.patch.later_traced, 0,
        "every carried chunk read back"
    );
    assert!(
        records.patch.later_reevaluated > 0,
        "buckets served at the first bounce and missed later re-evaluate from their chunk"
    );
    assert!(counts.record_resolves > 0, "missed chunks re-evaluate");
    assert!(
        counts.record_resolves < patch_rays(&scene) + probe_rays(&scene, &edit),
        "hit chunks re-evaluate nothing"
    );
    assert_equals_cold(&warm, &scene, &edit, "light edit");
}

// S3 (P24). Tinting L2 changes only the back side of B. The first later
// bounce reads both sides: A's and C's buckets, which read B, miss; B's,
// which reads A, hits. Later bounces read front sides, and B's front does
// not move, so every bucket hits there. The gather misses wherever it reads
// B, and hits under A, which it reads alone.
#[test]
fn a_back_side_only_change_misses_the_first_later_bounce_alone() {
    let scene = stack(false);
    let lights = lights();
    let (dir, _) = seeded(&scene, &lights);
    let copy = copy_cache(dir.path());
    let cache = open(copy.path());
    let edit = tinted(&lights, 1, 0.3);
    let ((warm, records), _) = bake_counted(&scene, &edit, &cache);
    let (hit, miss) = (true, false);
    assert_eq!(
        row_pattern(&records, &[A_Y, B_Y, C_Y]),
        vec![
            vec![miss, hit, miss],
            vec![hit, hit, hit],
            vec![hit, hit, hit],
            vec![hit, hit, hit],
        ],
        "rows A, B, C per later bounce"
    );
    let layout = layout_of(&scene, &edit, SPACING);
    assert!(brick_outcome(&records, &layout, UNDER_A), "A stands");
    assert!(
        !brick_outcome(&records, &layout, BELOW_B),
        "B's back changed"
    );
    assert!(
        !brick_outcome(&records, &layout, OVER_B),
        "B's back changed"
    );
    assert_eq!(traced(&records), 0);
    assert_equals_cold(&warm, &scene, &edit, "back-side edit");
}

// S2, S3 (P24). A brush placed between B and C crosses C's recorded rays,
// whose records name B, an unchanged face: C's buckets miss in every pass.
// A's and B's records, read faces and gathering patches stand, so they hit
// in every pass after re-evaluating; the brush's own new bucket misses. The
// gather below B hits; the bricks whose rays the brush crosses miss.
#[test]
fn a_brush_across_recorded_rays_misses_their_chunks_and_hits_the_rest() {
    let base = stack(false);
    let edited = stack(true);
    let lights = lights();
    let (dir, _) = seeded(&base, &lights);
    let copy = copy_cache(dir.path());
    let cache = open(copy.path());
    let ((warm, records), _) = bake_counted(&edited, &lights, &cache);
    assert!(
        records.patch.traced_for(RetraceReason::Crossing) > 0,
        "{:?} {:?}",
        records.patch,
        records.probe
    );
    let (hit, miss) = (true, false);
    assert_eq!(
        row_pattern(&records, &[A_Y, B_Y, D_Y, C_Y]),
        vec![vec![hit, hit, miss, miss]; LATER_BOUNCE_COUNT as usize],
        "rows A, B, the brush, C per later bounce"
    );
    let layout = layout_of(&edited, &lights, SPACING);
    assert!(brick_outcome(&records, &layout, BELOW_B), "below B stands");
    assert!(
        !brick_outcome(&records, &layout, OVER_B),
        "rays toward C cross the brush"
    );
    assert!(
        !brick_outcome(&records, &layout, UNDER_C),
        "rays toward C cross the brush"
    );
    assert_equals_cold(&warm, &edited, &lights, "brush edit");
}

/// Every file under `dir` the start-of-build sweep counts.
fn swept_total(dir: &Path) -> u64 {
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
    sizes(dir.to_path_buf())
        + sizes(dir.join("ray-records").join("chunks"))
        + sizes(dir.join("ray-records").join("refs"))
}

// S2 (P7). A no-op's volume hit stands in for every ray-chunk memo entry
// the volume's gather used: a sweep that must reclaim half the memo's bytes
// evicts only older unspared entries, and the next light edit still hits
// every chunk whose read source it leaves unchanged.
#[test]
fn after_a_no_op_and_a_sweep_a_light_edit_still_reevaluates_only_changed_chunks() {
    let scene = stack(false);
    let lights = lights();
    let root = tempfile::tempdir().expect("root");
    let map = map_file(root.path(), "stack.map");
    let dir = root.path().join("cache");
    let (base, _) = recorded_build(&dir, &map, u64::MAX, &scene, &lights, "base");
    assert!(base.chunks.entries_written > 0);
    let (no_op, _) = recorded_build(&dir, &map, u64::MAX, &scene, &lights, "no-op");
    assert_eq!(no_op.outcome, super::RecordOutcome::VolumeHit);
    // Newer unspared bytes than the memo's, twice every entry's: a sweep
    // that reclaims half of them takes the memo's entries first unless the
    // no-op spared them.
    let entries: u64 = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|file| file.path().is_file())
        .map(|file| file.metadata().unwrap().len())
        .sum();
    let junk = 2 * entries;
    let mut bytes = vec![0u8; junk as usize];
    blake3::Hasher::new()
        .update(b"incompressible")
        .finalize_xof()
        .fill(&mut bytes);
    open(&dir).put(&CacheKey::new("chunk memo test junk", 1, b"junk"), &bytes);
    let budget = swept_total(&dir) - junk / 2;
    let edit = tinted(&lights, 0, 0.3);
    let (records, _) = recorded_build(
        &dir,
        &map,
        budget,
        &scene,
        &edit,
        "light edit after a sweep",
    );
    let (hit, miss) = (true, false);
    assert_eq!(
        row_pattern(&records, &[A_Y, B_Y, C_Y]),
        vec![
            vec![hit, miss, hit],
            vec![miss, hit, miss],
            vec![hit, miss, hit],
            vec![miss, hit, miss],
        ],
        "the swept cache still serves every unchanged chunk"
    );
    assert_eq!(
        traced(&records),
        0,
        "no record was evicted: {:?} {:?}",
        records.patch,
        records.probe
    );
}

/// Two face ids whose first triangles' records fold alike, the smaller
/// first: distinct triangles a ray record cannot tell apart.
fn colliding_face_ids() -> (StableFaceId, StableFaceId) {
    let mut seen = std::collections::HashMap::new();
    for geometry in 1u128.. {
        let id = StableFaceId {
            geometry,
            variant: 0,
        };
        let folded = truncated_triangle_id(StableTriangleId {
            face: id,
            ordinal: 0,
        });
        if let Some(&earlier) = seen.get(&folded) {
            return (earlier, id);
        }
        seen.insert(folded, id);
    }
    unreachable!()
}

// S4 (P24). B is one triangle, so every ray that hits it records one value,
// and a face E, under B outside A's footprint, shares that value with E's
// stable id first. Each of C's records that hits B names both (as do B's
// own records that hit E): tinting L2,
// which changes B's back alone, misses C's buckets in the first later bounce
// only if the key reads every triangle a record names, not just the first.
// Equal cold.
#[test]
fn a_shared_record_misses_when_the_face_its_ray_hits_changes() {
    // B covers A's, C's and E's footprints with room to spare, so C reads
    // nothing past it.
    let mut b = [[0.0, B_Y, 0.0], [0.0, B_Y, 10.0], [30.0, B_Y, 0.0]]
        .map(Vec3::from)
        .to_vec();
    b.reverse();
    let polygons = vec![
        floor(0.0, 0.0, 12.0, 4.0, A_Y),
        b,
        ceiling(C_Y),
        floor(13.0, 0.0, 1.0, 1.0, -2.0),
    ];
    let mut geometry = geometry_of(&polygons);
    let (first, second) = colliding_face_ids();
    // Face 1 is B, face 3 is E.
    geometry.face_ids[3] = first;
    geometry.face_ids[1] = second;
    let scene = Scene::of(geometry);
    let lights = lights();
    let (dir, _) = seeded(&scene, &lights);
    let copy = copy_cache(dir.path());
    let cache = open(copy.path());
    let edit = tinted(&lights, 1, 0.3);
    let ((warm, records), _) = bake_counted(&scene, &edit, &cache);
    // B's own buckets whose rays hit E name B too, and rightly miss
    // beside those that do not: only C's row is read.
    let row = |bounce: u32| -> Vec<bool> {
        records
            .chunks
            .outcomes
            .iter()
            .filter(|&&(pass, coord, _)| {
                pass == ChunkPass::LaterBounce(bounce) && coord[1] == bucket_row(C_Y)
            })
            .map(|&(.., hit)| hit)
            .collect()
    };
    let (first, second) = (row(0), row(1));
    assert!(!first.is_empty());
    assert!(
        first.iter().all(|hit| !hit),
        "C reads B's changed back through the shared record: {first:?}"
    );
    assert!(
        second.iter().all(|&hit| hit),
        "B's front stands: {second:?}"
    );
    assert_equals_cold(&warm, &scene, &edit, "shared record");
}

// S5 (P27). A probe-spacing change misses every brick. Turning the probes
// past x = 8 invalid, geometry unchanged, misses the brick beside them
// whose own records stand, since its probes score their tiles against
// those neighbours, and hits the brick past them. Each equals cold.
#[test]
fn a_spacing_change_or_a_neighbour_validity_flip_misses_the_brick() {
    let scene = stack(false);
    let lights = lights();
    let (dir, _) = seeded(&scene, &lights);

    let copy = copy_cache(dir.path());
    let cache = open(copy.path());
    let (warm, records) = bake_at(&scene, &lights, Some(&cache), 0.5, MAX_PROBE_DEPTH_TILES);
    let gather = records.chunks.pass(ChunkPass::ProbeGather);
    assert_eq!((gather.hits, gather.misses > 0), (0, true), "{gather:?}");
    assert_equals_cold_at(
        &warm,
        &scene,
        &lights,
        0.5,
        MAX_PROBE_DEPTH_TILES,
        "spacing",
    );

    let flipped = stack(false).with_solid_beyond(8.0);
    let copy = copy_cache(dir.path());
    let cache = open(copy.path());
    let ((warm, records), _) = bake_counted(&flipped, &lights, &cache);
    let layout = layout_of(&flipped, &lights, SPACING);
    let beside = [7.5, 1.5, 1.5];
    let past = [3.5, 1.5, 1.5];
    let summary = format!(
        "patch {:?}, gather {:?}, {:?}",
        (0..LATER_BOUNCE_COUNT)
            .map(|b| records.chunks.pass(ChunkPass::LaterBounce(b)))
            .collect::<Vec<_>>(),
        records.chunks.pass(ChunkPass::ProbeGather),
        records.probe,
    );
    assert!(
        !brick_outcome(&records, &layout, beside),
        "a neighbour flipped: {summary}"
    );
    assert!(
        brick_outcome(&records, &layout, past),
        "no neighbour flipped: {summary}"
    );
    assert_eq!(traced(&records), 0, "the brick beside kept its records");
    assert_equals_cold(&warm, &flipped, &lights, "validity flip");
}

// S6 (P27). Tinting L2 leaves A's sums standing, so the bricks under A,
// which read A alone, hit and serve their probes' depth-tile candidates. At
// a cap one short of every candidate, the warm build yields the cold
// build's depth tiles, its dropped count and its depth-tile line, and a
// kept tile's probe sits in a served brick.
#[test]
fn a_brick_hit_yields_the_cold_depth_tiles_and_log_line() {
    let scene = stack(false);
    let lights = lights();
    let edit = tinted(&lights, 1, 0.3);
    let (uncapped, _) = bake_at(&scene, &edit, None, SPACING, MAX_PROBE_DEPTH_TILES);
    assert_eq!(uncapped.depth_tiles.dropped, 0);
    let candidates = uncapped.depth_tiles.section.tile_count();
    assert!(candidates > 1, "probes tile: {candidates}");
    let cap = candidates as u32 - 1;
    let dir = tempfile::tempdir().expect("cache dir");
    bake_at(&scene, &lights, Some(&open(dir.path())), SPACING, cap);
    let copy = copy_cache(dir.path());
    let cache = open(copy.path());

    let capture = LogCapture::start();
    let (cold, _) = bake_at(&scene, &edit, None, SPACING, cap);
    assert_eq!(cold.depth_tiles.dropped, 1, "the cap drops one");
    let line = format!(
        "Probe depth tiles: {} kept, 1 dropped past the {cap}-tile cap",
        cold.depth_tiles.section.tile_count()
    );
    capture.assert_logged_once(Level::Info, &line);
    capture.clear();
    let (warm, records) = bake_at(&scene, &edit, Some(&cache), SPACING, cap);
    capture.assert_logged_once(Level::Info, &line);
    assert_eq!(
        warm.depth_tiles, cold.depth_tiles,
        "id 59 and its dropped count"
    );
    assert_eq!(warm.section, cold.section);

    let layout = layout_of(&scene, &edit, SPACING);
    assert!(
        brick_outcome(&records, &layout, UNDER_A),
        "the brick under A hits"
    );
    let served: BTreeSet<[i32; 3]> = records
        .chunks
        .outcomes
        .iter()
        .filter(|&&(pass, _, hit)| pass == ChunkPass::ProbeGather && hit)
        .map(|&(_, brick, _)| brick)
        .collect();
    let tiled_and_served = cold
        .depth_tiles
        .section
        .probe_indices
        .iter()
        .filter(|&&probe| served.contains(&probe_brick(layout.lattice_coord(probe as usize))))
        .count();
    assert!(
        tiled_and_served > 0,
        "a kept tile's probe sits in a served brick"
    );
}

// S7 (P28). After the light edit above (buckets of A and C hit at the first
// later bounce and miss at the second), a second light edit from that
// build's cache traces no ray as unrecorded or lost, re-evaluates only the
// chunks whose read source it changed, and equals cold.
#[test]
fn a_hit_then_miss_files_its_chunk_and_the_next_edit_traces_nothing() {
    let scene = stack(false);
    let lights = lights();
    let (dir, _) = seeded(&scene, &lights);
    let first = tinted(&lights, 0, 0.3);
    let cache = open(dir.path());
    let ((warm, records), counts) = bake_counted(&scene, &first, &cache);
    assert_eq!(
        counts.bounce_rays + counts.gather_rays,
        0,
        "the first edit traces nothing"
    );
    assert_eq!(traced(&records), 0);
    assert_equals_cold(&warm, &scene, &first, "first light edit");

    let second = tinted(&first, 0, 0.6);
    let ((warm, records), counts) = bake_counted(&scene, &second, &cache);
    assert_eq!(counts.bounce_rays + counts.gather_rays, 0, "nothing traces");
    for reason in RetraceReason::ALL {
        assert_eq!(
            records.patch.traced_for(reason) + records.probe.traced_for(reason),
            0,
            "no ray traced for {reason:?}"
        );
    }
    assert_eq!(records.patch.later_traced, 0, "every filed chunk read back");
    let (hit, miss) = (true, false);
    assert_eq!(
        row_pattern(&records, &[A_Y, B_Y, C_Y]),
        vec![
            vec![hit, miss, hit],
            vec![miss, hit, miss],
            vec![hit, miss, hit],
            vec![miss, hit, miss],
        ]
    );
    assert_equals_cold(&warm, &scene, &second, "second light edit");
}

// X2 (P16). A cold build stopped right after its first ray-chunk memo
// entries are filed, before the stage ends (no manifest, no volume), then
// re-run: the filed entries serve and the rest evaluate, equal to cold.
#[test]
fn a_build_stopped_after_a_chunk_memo_entry_reruns_equal_to_cold() {
    let scene = stack(false);
    let lights = lights();
    let dir = tempfile::tempdir().expect("cache dir");
    let filed = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&filed);
    let stopping = open(dir.path()).with_entry_write_hook(move |stage| {
        if stage == SH_RAY_CHUNK_STAGE_ID {
            counter.fetch_add(1, Ordering::SeqCst);
            panic!("the build stops after a ray-chunk memo entry is filed");
        }
    });
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        counted(1, || bake(&scene, &lights, Some(&stopping)))
    }));
    assert!(stopped.is_err(), "the hook stops the build");
    let written = stopping.test_written_entries(SH_RAY_CHUNK_STAGE_ID).len();
    assert_eq!(written, filed.load(Ordering::SeqCst));
    assert!(written >= 1);
    assert!(
        stopping
            .test_written_entries(SH_BASE_VOLUME_STAGE_ID)
            .is_empty()
    );

    let cache = open(dir.path());
    let ((warm, records), _) = bake_counted(&scene, &lights, &cache);
    let hits = records
        .chunks
        .outcomes
        .iter()
        .filter(|(.., hit)| *hit)
        .count();
    assert_eq!(
        hits, written,
        "each filed entry serves: {:?}",
        records.chunks
    );
    assert_equals_cold(&warm, &scene, &lights, "re-run after a stop");
}

// X3. The memo's warm output is the same at one worker and at many.
#[test]
fn a_warm_build_serving_chunks_is_the_same_at_one_worker_and_many() {
    let scene = stack(false);
    let lights = lights();
    let (dir, _) = seeded(&scene, &lights);
    let edit = tinted(&lights, 0, 0.3);
    let (one_dir, many_dir) = (copy_cache(dir.path()), copy_cache(dir.path()));
    let (one, many) = (open(one_dir.path()), open(many_dir.path()));
    let ((serial, _), _) = counted(1, || bake(&scene, &edit, Some(&one)));
    let ((parallel, _), _) = counted(4, || bake(&scene, &edit, Some(&many)));
    assert_eq!(serial.section, parallel.section);
    assert_eq!(serial.depth_tiles, parallel.depth_tiles);
}
