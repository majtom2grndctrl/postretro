use std::collections::HashSet;

use glam::{Mat4, Vec3};
use postretro_level_format::cell_residency_set::{
    CellResidencySetSection, DEFAULT_LEAD, ResidencyEntry,
};

use super::bake_gap::{self, BakeGapRecord, FramePose, FrameResult, Sequence};
use super::poses::{self, PoseSet, WorldPose};
use super::ray_sweep::{self, MissKind, PoseRow, RayMiss, SweepRecord};
use super::samples::{self, SurfaceSamples};
use super::structure;
use super::substrate::{self, SubstrateRecord};
use super::uncapped;

fn pose(label: &str, x: f32) -> WorldPose {
    WorldPose {
        label: label.to_string(),
        eye: Vec3::new(x, 1.5, -0.1 * x + 1.0e-7),
        yaw_degrees: 90.0,
        pitch_degrees: -15.0,
    }
}

#[test]
fn pose_file_round_trips_every_float_bit_for_bit() {
    let set = PoseSet {
        notes: vec!["grid spacing=2 m".to_string()],
        poses: vec![pose("g0.0.0@0", 1.0 / 3.0), pose("fc:P1", -17.78)],
    };
    let back = poses::parse_poses(&poses::format_poses(&set)).unwrap();
    assert_eq!(back, set);
    assert!(back.poses[0].same_pose(&set.poses[0]));
}

#[test]
fn frame_cost_import_lifts_the_capsule_centre_to_the_eye() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("poses.txt");
    std::fs::write(
        &file,
        "P1 -17.78,1.0,-13.8176,90,0\n\nC1 -3.25,1.0,-3.25,0,15\n",
    )
    .unwrap();
    let imported = poses::import_frame_cost(file.to_str().unwrap()).unwrap();
    assert_eq!(imported.len(), 2);
    assert_eq!(imported[0].label, "fc:P1");
    assert_eq!(imported[0].eye, Vec3::new(-17.78, 1.5, -13.8176));
    assert_eq!(imported[1].pitch_degrees, 15.0);
}

#[test]
fn grid_spacing_never_drops_below_the_floor_and_rounds_up() {
    assert_eq!(poses::grid_spacing(10.0, 600), 1.0);
    // 10_000 m² over 100 columns wants 10 m.
    assert_eq!(poses::grid_spacing(10_000.0, 100), 10.0);
    // 10_000 m² over 600 columns wants 4.08 m, rounded up to 4.25 m.
    assert_eq!(poses::grid_spacing(10_000.0, 600), 4.25);
}

fn row(pose: WorldPose, path: &str, misses: &[u32]) -> PoseRow {
    PoseRow {
        pose,
        fields: vec![
            ("path".to_string(), path.to_string()),
            ("misses".to_string(), misses.len().to_string()),
        ],
        misses: misses
            .iter()
            .map(|&ray| RayMiss {
                ray,
                point: Vec3::new(1.0, 2.0, 3.0),
                cell: 7,
                kind: MissKind::Drawn,
            })
            .collect(),
    }
}

fn sweep(rows: Vec<PoseRow>) -> SweepRecord {
    SweepRecord {
        bake: "id51=none".to_string(),
        camera: "rays 4x2".to_string(),
        samples: None,
        rows,
    }
}

#[test]
fn sweep_record_round_trips() {
    let record = sweep(vec![
        row(pose("a", 1.0), "portal", &[3, 5]),
        row(pose("b", 2.0), "portal", &[]),
    ]);
    let back = ray_sweep::parse_record(&ray_sweep::format_record(&record)).unwrap();
    assert_eq!(back, record);
}

#[test]
fn unpaired_sweep_fails_on_any_miss_or_trip() {
    let clean = sweep(vec![row(pose("a", 1.0), "portal", &[])]);
    assert!(ray_sweep::verdict(None, &clean).passed());
    let missed = sweep(vec![row(pose("a", 1.0), "portal", &[4])]);
    assert!(!ray_sweep::verdict(None, &missed).passed());
    let tripped = sweep(vec![row(pose("a", 1.0), "step_limit", &[])]);
    assert!(!ray_sweep::verdict(None, &tripped).passed());
}

#[test]
fn paired_sweep_reports_a_carried_miss_and_fails_a_new_one() {
    let before = sweep(vec![row(pose("a", 1.0), "portal", &[4])]);
    let carried = sweep(vec![row(pose("a", 1.0), "portal", &[4])]);
    let verdict = ray_sweep::verdict(Some(&before), &carried);
    assert!(verdict.passed());
    assert_eq!(verdict.by_kind[0], [("a".to_string(), 0, 1)]);
    let new = sweep(vec![row(pose("a", 1.0), "portal", &[4, 9])]);
    let verdict = ray_sweep::verdict(Some(&before), &new);
    assert!(!verdict.passed());
    assert_eq!(verdict.by_kind[0][0].1, 1, "only ray 9 is new");
}

/// One pose with one missed ray of `kind`.
fn sweep_missing(kind: MissKind) -> SweepRecord {
    let mut row = row(pose("a", 1.0), "portal", &[]);
    row.fields
        .push((format!("{}_misses", kind.label()), "1".to_string()));
    row.misses.push(RayMiss {
        ray: 2,
        point: Vec3::ZERO,
        cell: 1,
        kind,
    });
    sweep(vec![row])
}

#[test]
fn a_miss_across_an_opening_with_no_portal_fails_unless_carried() {
    let record = sweep_missing(MissKind::Culled);
    let verdict = ray_sweep::verdict(None, &record);
    assert!(!verdict.passed());
    assert_eq!(verdict.by_kind[1], [("a".to_string(), 1, 1)]);
    assert!(ray_sweep::verdict(Some(&record), &record).passed());
}

#[test]
fn a_miss_in_a_faceless_cell_is_reported_never_failed() {
    let record = sweep_missing(MissKind::Faceless);
    let back = ray_sweep::parse_record(&ray_sweep::format_record(&record)).unwrap();
    assert_eq!(back, record);
    let verdict = ray_sweep::verdict(None, &record);
    assert!(verdict.passed());
    assert_eq!(verdict.by_kind[2], [("a".to_string(), 1, 1)]);
}

#[test]
fn paired_sweep_is_invalid_when_world_poses_differ() {
    let before = sweep(vec![row(pose("a", 1.0), "portal", &[])]);
    let moved = sweep(vec![row(pose("a", 1.0 + 1.0e-6), "portal", &[])]);
    let verdict = ray_sweep::verdict(Some(&before), &moved);
    assert!(verdict.invalid.is_some());
    assert!(!verdict.passed());
}

fn gap(deferred_texels: &[u64]) -> BakeGapRecord {
    let frames = deferred_texels
        .iter()
        .enumerate()
        .map(|(i, &texels)| {
            (
                FramePose {
                    eye: Vec3::new(i as f32 * 0.1, 1.5, 0.3),
                    yaw: 1.0 / 3.0,
                    pitch: 0.0,
                },
                FrameResult {
                    deferred: u32::from(texels > 0),
                    deferred_texels: texels,
                    ..FrameResult::default()
                },
            )
        })
        .collect();
    BakeGapRecord {
        bake: "id51=abc".to_string(),
        modes: "completed reads".to_string(),
        pool_policy: postretro_render_cpu::lightmap_pool::POOL_POLICY_IDENTITY.to_string(),
        sequences: vec![Sequence {
            label: "random walk".to_string(),
            spawn: Vec3::new(0.25, 1.5, 0.75),
            frames,
        }],
    }
}

#[test]
fn bake_gap_record_round_trips() {
    let record = gap(&[0, 64, 0]);
    let back = bake_gap::parse_record(&bake_gap::format_record(&record)).unwrap();
    assert_eq!(back, record);
}

#[test]
fn bake_gap_compares_texel_area_summed_per_sequence() {
    let before = gap(&[0, 256, 0]);
    // Fewer, larger deferrals elsewhere in the walk, same total: passes.
    let moved = gap(&[128, 0, 128]);
    assert!(bake_gap::verdict(Some(&before), &moved).passed());
    let worse = gap(&[0, 256, 1]);
    assert!(!bake_gap::verdict(Some(&before), &worse).passed());
}

#[test]
fn bake_gap_zero_before_must_stay_zero() {
    let before = gap(&[0, 0, 0]);
    assert!(bake_gap::verdict(Some(&before), &gap(&[0, 0, 0])).passed());
    assert!(!bake_gap::verdict(Some(&before), &gap(&[0, 1, 0])).passed());
}

#[test]
fn portal_shape_measures_a_unit_square() {
    let square = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ];
    let (area, normal, aspect) = structure::portal_shape(&square);
    assert!((area - 1.0).abs() < 1.0e-6);
    assert!((normal.z.abs() - 1.0).abs() < 1.0e-6);
    assert!((aspect - std::f32::consts::SQRT_2).abs() < 1.0e-5);
}

#[test]
fn bake_gap_pair_is_invalid_when_pool_policy_differs() {
    let before = gap(&[0, 64, 0]);
    let mut this = gap(&[0, 64, 0]);
    this.pool_policy = "per-drain sizing".to_string();
    let verdict = bake_gap::verdict(Some(&before), &this);
    assert!(verdict.invalid.is_some());
    assert!(!verdict.passed());
}

#[test]
fn bake_gap_rejects_record_one() {
    let text = "postretro-bake-gap-world-record 1\nbake x\nmodes y\n";
    assert!(bake_gap::parse_record(text).is_err());
}

#[test]
fn sweep_record_round_trips_its_surface_sample_label() {
    let mut record = sweep(vec![row(pose("a", 1.0), "portal", &[])]);
    record.samples = Some("count=12 interior=11 file=/x/map.samples".to_string());
    let back = ray_sweep::parse_record(&ray_sweep::format_record(&record)).unwrap();
    assert_eq!(back, record);
}

#[test]
fn paired_sweep_is_invalid_when_surface_sample_counts_differ() {
    let mut before = sweep(vec![row(pose("a", 1.0), "portal", &[])]);
    before.samples = Some("count=12 interior=12 file=/a".to_string());
    let mut same = before.clone();
    // Another build locates fewer samples interior: still the same file.
    same.samples = Some("count=12 interior=9 file=/b".to_string());
    assert!(ray_sweep::verdict(Some(&before), &same).passed());
    let mut other = before.clone();
    other.samples = Some("count=13 interior=13 file=/a".to_string());
    let verdict = ray_sweep::verdict(Some(&before), &other);
    assert!(verdict.invalid.is_some());
    assert!(!verdict.passed());
}

#[test]
fn harness_sample_file_reads_hex_bit_patterns_exactly() {
    let points = [
        Vec3::new(-30.36, 37.26, -203.55),
        Vec3::new(1.0 / 3.0, 0.0, -0.0),
    ];
    let text: String = points
        .iter()
        .map(|p| {
            format!(
                "{:08x} {:08x} {:08x}\n",
                p.x.to_bits(),
                p.y.to_bits(),
                p.z.to_bits()
            )
        })
        .collect();
    let back = samples::parse_points(&text).unwrap();
    assert_eq!(back.len(), 2);
    for (a, b) in back.iter().zip(&points) {
        assert_eq!(
            a.to_array().map(f32::to_bits),
            b.to_array().map(f32::to_bits)
        );
    }
    assert!(samples::parse_points("3f800000 3f800000\n").is_err());
    assert!(samples::parse_points("3f800000 3f800000 3f800000 0\n").is_err());
}

/// Eye at the origin looking down -Z with the walk's projection.
fn forward_view_proj() -> Mat4 {
    let view = glam::camera::rh::view::look_at_mat4(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
    let aspect = 16.0 / 9.0;
    let vfov = 2.0 * ((100.0f32.to_radians() / 2.0).tan() / aspect).atan();
    glam::camera::rh::proj::directx::perspective(vfov, aspect, 0.1, 4096.0) * view
}

#[test]
fn drawn_surface_counts_samples_in_reached_cells_inside_the_frustum() {
    let samples = SurfaceSamples {
        file: "x".to_string(),
        count: 5,
        per_cell: vec![
            // Reached: two ahead, one behind the eye, one far off to the side.
            vec![
                Vec3::new(0.0, 0.0, -5.0),
                Vec3::new(1.0, 0.5, -20.0),
                Vec3::new(0.0, 0.0, 5.0),
                Vec3::new(100.0, 0.0, -1.0),
            ],
            // Ahead, but its cell is not reached.
            vec![Vec3::new(0.0, 0.0, -8.0)],
        ],
    };
    assert_eq!(samples.interior(), 5);
    assert_eq!(
        uncapped::drawn_surface(&samples, &[0], forward_view_proj()),
        2
    );
    assert_eq!(
        uncapped::drawn_surface(&samples, &[0, 1], forward_view_proj()),
        3
    );
    assert_eq!(
        uncapped::drawn_surface(&samples, &[], forward_view_proj()),
        0
    );
}

#[test]
fn fixed_positions_take_one_eye_per_standing_point_and_thin_by_a_whole_stride() {
    let mut set = Vec::new();
    for column in 0..1_500 {
        for yaw in poses::GRID_YAWS_DEGREES {
            set.push(WorldPose {
                label: format!("g{column}@{yaw}"),
                eye: Vec3::new(column as f32, 1.5, 0.0),
                yaw_degrees: yaw,
                pitch_degrees: 0.0,
            });
        }
    }
    let positions = substrate::fixed_positions(&set);
    // 1,500 points over a 700 bound: stride 3, 500 kept.
    assert_eq!(positions.len(), 500);
    assert_eq!(positions[1], Vec3::new(3.0, 1.5, 0.0));
    assert_eq!(substrate::fixed_positions(&set[..8]).len(), 2);
}

fn residency(sets: &[&[(u32, u32)]]) -> CellResidencySetSection {
    let mut offsets = vec![0];
    let mut entries = Vec::new();
    for set in sets {
        let mut set: Vec<ResidencyEntry> = set
            .iter()
            .map(|&(cell_id, lead)| ResidencyEntry { lead, cell_id })
            .collect();
        set.sort();
        entries.extend(set);
        offsets.push(entries.len() as u32);
    }
    CellResidencySetSection {
        max_lead: DEFAULT_LEAD,
        offsets,
        entries,
    }
}

fn tallied(fields: &[(String, String)], key: &str) -> u64 {
    fields
        .iter()
        .find(|(k, _)| k == key)
        .unwrap_or_else(|| panic!("no {key}"))
        .1
        .parse()
        .unwrap()
}

#[test]
fn substrate_tally_reads_line_of_sight_pairs_against_the_lead_zero_set() {
    // Positions 0..2 stand in cells 0..2; position 3 is outside the interior.
    let eyes = [
        Vec3::ZERO,
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(100.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    ];
    let at = [Some(0), Some(1), Some(2), None];
    let n = eyes.len();
    // Every placed pair sees the other.
    let los: Vec<bool> = (0..n * n)
        .map(|k| k / n != k % n && at[k / n].is_some() && at[k % n].is_some())
        .collect();
    // Cell 0 holds cell 1 only at lead 16 m; cell 1 holds cell 0 at lead 0.
    let section = residency(&[&[(0, 0), (1, DEFAULT_LEAD)], &[(1, 0), (0, 0)], &[(2, 0)]]);
    let graded: HashSet<(usize, usize)> = [(0, 1)].into();
    let surface = [10u64, 20, 40];
    let fields = substrate::tally(&substrate::Inputs {
        eyes: &eyes,
        at: &at,
        los: &los,
        cell_count: 3,
        residency: Some(&section),
        graded: Some(&graded),
        samples_per_cell: Some(&surface),
    });
    assert_eq!(tallied(&fields, "placed"), 3);
    // Ordered pairs: only 1 -> 0 lies in the lead-0 set.
    assert_eq!(tallied(&fields, "los_pairs"), 6);
    assert_eq!(tallied(&fields, "los_outside_lead0"), 5);
    assert_eq!(tallied(&fields, "near_positions_lead0"), 1);
    assert_eq!(tallied(&fields, "near_positions_lead16"), 2);
    assert_eq!(tallied(&fields, "set_cells_lead0"), 4);
    assert_eq!(tallied(&fields, "set_cells_lead16"), 5);
    assert_eq!(tallied(&fields, "set_surface_lead0"), 10 + 20 + 10 + 40);
    assert_eq!(
        tallied(&fields, "set_surface_lead16"),
        10 + 20 + 20 + 10 + 40
    );
    // Within 30 m and placed: 0-1 only, which holds a graded record.
    assert_eq!(tallied(&fields, "pairs_within_30m"), 1);
    assert_eq!(tallied(&fields, "pairs_within_30m_held"), 1);
}

fn substrate_record(outside: u64, pairs: u64, digest: &str) -> SubstrateRecord {
    SubstrateRecord {
        bake: "id51=abc".to_string(),
        fields: vec![
            ("positions_digest".to_string(), digest.to_string()),
            ("los_pairs".to_string(), pairs.to_string()),
            ("los_outside_lead0".to_string(), outside.to_string()),
        ],
    }
}

#[test]
fn substrate_record_round_trips() {
    let record = substrate_record(3, 1_000, "00ff");
    let back = substrate::parse_record(&substrate::format_record(&record)).unwrap();
    assert_eq!(back, record);
}

#[test]
fn line_of_sight_guard_passes_a_lower_share_or_one_under_a_tenth_of_a_percent() {
    let before = substrate_record(70, 1_000, "a");
    assert!(substrate::verdict(Some(&before), &substrate_record(70, 1_000, "a")).passed());
    assert!(substrate::verdict(Some(&before), &substrate_record(0, 1_000, "a")).passed());
    assert!(!substrate::verdict(Some(&before), &substrate_record(71, 1_000, "a")).passed());
    let clean = substrate_record(0, 10_000, "a");
    // Rising from zero to under 0.1% passes; to 0.1% fails.
    assert!(substrate::verdict(Some(&clean), &substrate_record(9, 10_000, "a")).passed());
    assert!(!substrate::verdict(Some(&clean), &substrate_record(10, 10_000, "a")).passed());
    let moved = substrate::verdict(Some(&before), &substrate_record(0, 1_000, "b"));
    assert!(moved.invalid.is_some());
    assert!(!moved.passed());
}

// P37 (AC 22): the bake-gap gate replays at levers that lift the drain
// budget, through the walk's own rig; the completed-reads walk's levers pin
// a priced clock on the same rig.
#[test]
fn the_bake_gap_gate_replays_lifted_and_the_walk_pins_its_clock() {
    use super::super::Rig;
    use super::super::levers::{Levers, resolve_drain_budget};
    use super::super::modes::ReadsMode;
    use crate::lightmap_streaming::prl_test_fixture::StreamedLightmapPrl;

    assert!(bake_gap::GATE_LEVERS.drain_budget.is_none());
    let level = StreamedLightmapPrl::write();
    let world = level.load();
    let gate = Rig::new(&world, bake_gap::GATE_LEVERS, ReadsMode::CompletedReads);
    assert!(
        !gate.driver.mirror().model().budgets_drains(),
        "the gate plans lifted"
    );
    let pinned = Levers {
        drain_budget: resolve_drain_budget(ReadsMode::CompletedReads, None, None, None).unwrap(),
        ..bake_gap::GATE_LEVERS
    };
    let walk = Rig::new(&world, pinned, ReadsMode::CompletedReads);
    assert!(
        walk.driver.mirror().model().budgets_drains(),
        "the walk plans priced"
    );
}
