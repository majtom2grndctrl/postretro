// Geometry-knot placement against the bake's own enclosing rule: every
// enclosure end of every near-field probe gets a pose just inside and one
// clear outside, on lattice and off it, for several brushes, a bent path
// and a ramped mover.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Mover probe channel, Poses)

use glam::{DVec3, Vec3};
use postretro_level_format::mover_probe_channel::ramped_knot;
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_test_log_capture::LogCapture;

use super::geometry_knots::{
    INSIDE_KNOT_MARGIN_M, KNOT_MERGE_TOLERANCE_M, OUTSIDE_KNOT_DISTANCE_M, clear_of_band,
};
use super::layer_bands::{BandKind, clear_authored_knots, poses_in_band};
use super::placement::{AUTO_POSE_CAP, KnotCounts, even_knots, pose_count};
use super::pose::{AnalysedMover, MoverPoses, Pose, Terminus};
use super::tests::{box_brush, mover, waypoint};
use super::travel::PathTravel;
use crate::map_data::{BrushPlane, BrushVolume, MapKinematicMover, MapKinematicWaypoint};
use crate::mover_probe_channel::{MoverRecords, NearFieldDomain, enclosure_inset, pose_held_bytes};
use crate::partition::Aabb;
use crate::sh_bake::{ProbeGridLayout, vec3_from};

const SPACING: f32 = 1.0;

/// Slack on the knot distances the tests read back, in metres of travel:
/// the `f32` rounding of t and of the posed offset.
const SLOP_M: f64 = 1.0e-4;

/// A full lattice at `SPACING`, `dims` probes from `min`, every probe valid.
fn lattice(min: DVec3, dims: [u32; 3]) -> ProbeGridLayout {
    let mut probe_positions = Vec::new();
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let step = DVec3::new(f64::from(x), f64::from(y), f64::from(z));
                probe_positions.push(min + step * f64::from(SPACING));
            }
        }
    }
    let validity = vec![1; probe_positions.len()];
    ProbeGridLayout {
        origin: min,
        lattice_min: [0; 3],
        dims,
        cell_size: [SPACING; 3],
        far_sentinel: 4.0 * SPACING * 3.0_f32.sqrt(),
        probe_positions,
        validity,
    }
}

/// A mover of `brushes` on a path through `points`, `w0`, `w1`, ….
fn on_path(
    brushes: Vec<BrushVolume>,
    points: &[DVec3],
    light_poses: Option<u32>,
) -> (MapKinematicMover, Vec<MapKinematicWaypoint>) {
    let mut slab = mover(0, "slab", "w0", brushes);
    slab.light_poses = light_poses;
    let waypoints = points
        .iter()
        .enumerate()
        .map(|(index, &origin)| {
            let next = if index + 1 < points.len() {
                format!("w{}", index + 1)
            } else {
                String::new()
            };
            waypoint(&format!("w{index}"), &next, origin)
        })
        .collect();
    (slab, waypoints)
}

fn placed(
    mover: &MapKinematicMover,
    waypoints: &[MapKinematicWaypoint],
    probes: &ProbeGridLayout,
) -> MoverPoses {
    let mut poses = MoverPoses::resolve(std::slice::from_ref(mover), waypoints);
    poses
        .place_poses(std::slice::from_ref(mover), SPACING, probes)
        .expect("the mover places");
    poses
}

/// Where, independently of placement's interval algebra, the posed mover
/// encloses `probe`: the bake's own predicate ([`Pose::encloses`]) sampled
/// along the runtime's path rule and each change refined by bisection on
/// `f32` t, as closed intervals of enclosed t. Two intervals join only at a
/// seam: a gap shorter than [`SEAM_GAP_M`] of travel over which every
/// sampled pose holds the probe inside the mover's solid grown by a tenth of
/// a millimetre. A longer gap, or one that leaves the solid, keeps its two
/// ends.
fn sampled_enclosure(
    mover: &MapKinematicMover,
    travel: &PathTravel,
    probe: Vec3,
) -> Vec<(f32, f32)> {
    let posed = |t: f32| Pose::new("", &mover.brush_volumes, travel.mid_offset(t));
    let encloses = |t: f32| posed(t).encloses(probe);
    // Refine a change between `out` (not enclosed) and `inside` to the
    // nearest enclosed t.
    let refine = |mut inside: f32, mut out: f32| {
        loop {
            let middle = 0.5 * (inside + out);
            if middle == inside || middle == out {
                return inside;
            }
            if encloses(middle) {
                inside = middle;
            } else {
                out = middle;
            }
        }
    };
    const SAMPLES: u32 = 8_000;
    let mut intervals = Vec::new();
    let mut start: Option<f32> = None;
    let mut previous = (0.0_f32, false);
    for step in 0..=SAMPLES {
        let t = step as f32 / SAMPLES as f32;
        let now = encloses(t);
        match (previous.1, now) {
            (false, true) => {
                start = Some(if step == 0 {
                    0.0
                } else {
                    refine(t, previous.0)
                })
            }
            (true, false) => {
                intervals.push((start.take().expect("open"), refine(previous.0, t)));
            }
            _ => {}
        }
        previous = (t, now);
    }
    if let Some(start) = start {
        intervals.push((start, 1.0));
    }
    let length = f64::from(travel.length());
    let seam = |a: f32, b: f32| {
        f64::from(b - a) * length < SEAM_GAP_M
            && (1..32).all(|k| {
                posed(a + (b - a) * k as f32 / 32.0).contains_by(probe.as_dvec3(), -1.0e-4)
            })
    };
    let mut joined: Vec<(f32, f32)> = Vec::new();
    for interval in intervals {
        match joined.last_mut() {
            Some(last) if seam(last.1, interval.0) => last.1 = interval.1,
            _ => joined.push(interval),
        }
    }
    joined
}

/// The longest gap, in metres of travel, the oracle joins as a seam: far
/// past the enclosing inset either side of a face met at any slant these
/// tests use, far short of a wall's height.
const SEAM_GAP_M: f64 = 0.05;

/// How far, in metres of travel, from `end` toward `far` the probe first
/// sits clear of the lift band, sampled about every millimetre and refined
/// by bisection; `None` where it never does.
fn nearest_clear(
    mover: &MapKinematicMover,
    travel: &PathTravel,
    probe: Vec3,
    end: f64,
    far: f64,
) -> Option<f64> {
    let length = f64::from(travel.length());
    let clear = |t: f64| {
        clear_of_band(
            &Pose::new("", &mover.brush_volumes, travel.mid_offset(t as f32)),
            probe,
        )
    };
    let steps = ((far - end).abs() * length / 0.001).clamp(64.0, 8192.0) as u32;
    let at = |k: u32| end + (far - end) * f64::from(k) / f64::from(steps);
    let first = (1..=steps).find(|&k| clear(at(k)))?;
    let (mut held, mut free) = (at(first - 1), at(first));
    for _ in 0..40 {
        let middle = 0.5 * (held + free);
        if clear(middle) {
            free = middle;
        } else {
            held = middle;
        }
    }
    Some((free - end).abs() * length)
}

/// The knot checks every case shares, for a mover whose faces each probe
/// crosses at no shallower than `slant`, the least |cos| between the travel
/// and a crossed face's normal (1 where every crossing is square). For each
/// near-field probe and each end of each of its enclosure intervals strictly
/// inside the path, some knot lies just inside, within the inside margin of
/// travel (or the side guard along the face, where farther) plus the merge
/// tolerance, and its pose encloses the probe; and, wherever travel on that
/// side short of the neighbouring interval leaves the probe clear of the
/// lift band, some knot lies there, near the outside distance of travel or
/// the first clear pose, whichever is farther, within the merge tolerance
/// (nearer only where a terminus or the middle of the gap to the next
/// enclosure comes first), and its pose leaves the probe clear of the band
/// ([`clear_of_band`]). Returns the ends checked.
fn assert_every_enclosure_end_is_bracketed(
    mover: &MapKinematicMover,
    poses: &MoverPoses,
    probes: &ProbeGridLayout,
    slant: f64,
) -> usize {
    let analysed: &AnalysedMover = &poses.analysed[0];
    let travel = PathTravel::new(&analysed.path);
    let length = f64::from(travel.length());
    let knots: Vec<f64> = analysed.knots.iter().map(|&t| f64::from(t)).collect();
    let metres = |a: f64, b: f64| (a - b) * length;
    let domain = NearFieldDomain::new(analysed, SPACING);
    let mut ends = 0;
    for index in domain.valid_probes(probes) {
        let probe = vec3_from(probes.probe_positions[index as usize]);
        let intervals = sampled_enclosure(mover, &travel, probe);
        for (at, &(a, b)) in intervals.iter().enumerate() {
            let (a, b) = (f64::from(a), f64::from(b));
            let before = at.checked_sub(1).map(|i| f64::from(intervals[i].1));
            let after = intervals.get(at + 1).map(|next| f64::from(next.0));
            // (end, toward the inside, room to the terminus or gap middle,
            // the clear side's far end)
            let mut checks = Vec::new();
            if a > 0.0 {
                let room = before.map_or(metres(a, 0.0), |b0| 0.5 * metres(a, b0));
                checks.push((a, 1.0, room, b, before.unwrap_or(0.0)));
            }
            if b < 1.0 {
                let room = after.map_or(metres(1.0, b), |a1| 0.5 * metres(a1, b));
                checks.push((b, -1.0, room, a, after.unwrap_or(1.0)));
            }
            for (end, inward, room, other_end, far) in checks {
                ends += 1;
                let span = metres(other_end, end).abs();
                let margin = INSIDE_KNOT_MARGIN_M.max(0.001 / slant) + KNOT_MERGE_TOLERANCE_M;
                let inside = knots.iter().enumerate().any(|(k, &t)| {
                    let depth = inward * metres(t, end);
                    depth >= 0.0
                        && depth <= margin.min(span) + SLOP_M
                        && analysed.poses[k].encloses(probe)
                });
                assert!(
                    inside,
                    "probe {probe}: no enclosing knot just inside the end at t {end:.6}; knots \
                     {knots:?}"
                );
                // A side the band covers all the way to a terminus or the
                // neighbouring interval holds no outside knot.
                let Some(clears) = nearest_clear(mover, &travel, probe, end, far) else {
                    continue;
                };
                let (least, most) = (
                    OUTSIDE_KNOT_DISTANCE_M.min(room) - KNOT_MERGE_TOLERANCE_M - SLOP_M,
                    OUTSIDE_KNOT_DISTANCE_M.max(clears) + KNOT_MERGE_TOLERANCE_M + SLOP_M,
                );
                let outside = knots.iter().enumerate().any(|(k, &t)| {
                    let distance = -inward * metres(t, end);
                    distance > 0.0
                        && distance >= least
                        && distance <= most
                        && distance <= metres(far, end).abs()
                        && clear_of_band(&analysed.poses[k], probe)
                });
                assert!(
                    outside,
                    "probe {probe}: no knot clear of the band {least:.4}–{most:.4} m outside the \
                     end at t {end:.6}; knots {knots:?}"
                );
            }
        }
    }
    ends
}

/// For a mover whose every brush crosses whole probe layers square, so
/// each knot is placed for every probe of a layer alike: every geometry
/// knot's pose either encloses each near-field probe or leaves it clear of
/// the lift band, so none stores a state the mover's solid half darkens.
/// Where brushes graze other layers, a knot one probe needs may sit in
/// another's band, so the broader cases skip this.
fn assert_no_geometry_knot_in_a_band(
    mover: &MapKinematicMover,
    poses: &MoverPoses,
    probes: &ProbeGridLayout,
) {
    let analysed: &AnalysedMover = &poses.analysed[0];
    let travel = PathTravel::new(&analysed.path);
    let even = even_knots(pose_count(travel.length(), SPACING, mover.light_poses).count);
    let geometry: Vec<usize> = (1..analysed.knots.len() - 1)
        .filter(|&k| !even.contains(&analysed.knots[k]))
        .collect();
    for index in NearFieldDomain::new(analysed, SPACING).valid_probes(probes) {
        let probe = vec3_from(probes.probe_positions[index as usize]);
        for &k in &geometry {
            let pose = &analysed.poses[k];
            assert!(
                pose.encloses(probe) || clear_of_band(pose, probe),
                "probe {probe}: the geometry knot at t {} sits in its lift band",
                analysed.knots[k]
            );
        }
    }
}

/// A convex brush of `planes` (`n · p ≤ d`, unit normals) with `bounds`.
fn brush(planes: &[(DVec3, f64)], min: DVec3, max: DVec3) -> BrushVolume {
    BrushVolume {
        planes: planes
            .iter()
            .map(|&(normal, distance)| BrushPlane {
                normal: normal.normalize(),
                distance,
            })
            .collect(),
        sides: Vec::new(),
        aabb: Aabb { min, max },
    }
}

/// A slab 0.1 m thick along x and 3 m square, its near face at x = 0.
fn slab() -> BrushVolume {
    box_brush(DVec3::new(-0.1, 0.0, 0.0), DVec3::new(0.0, 3.0, 3.0))
}

fn geometry_count(poses: &MoverPoses) -> u32 {
    poses.analysed[0].knot_counts.geometry
}

#[test]
fn a_slab_moving_along_a_lattice_axis_gets_a_knot_inside_and_outside_every_enclosure_end() {
    // Four metres along +x through probe layers at x 0.5 … 3.5: each layer
    // is enclosed for the slab's thickness less the inset at both faces.
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(
        vec![slab()],
        &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)],
        None,
    );
    let poses = placed(&slab, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&slab, &poses, &probes, 1.0);
    assert_no_geometry_knot_in_a_band(&slab, &poses, &probes);
    assert!(
        ends >= 8,
        "every layer the slab crosses has two ends ({ends})"
    );
    // Every probe of a layer shares its ends, so a layer's eight knots merge
    // into four: inside and outside at both faces. Four layers, sixteen
    // geometry knots; the five even poses stay, none within the tolerance.
    let analysed = &poses.analysed[0];
    assert_eq!(
        analysed.knot_counts,
        KnotCounts {
            even: 5,
            geometry: 16
        }
    );
    assert_eq!(analysed.knots.len(), 21);
    assert_eq!(analysed.poses.len(), 21);
    assert!(analysed.knots.windows(2).all(|pair| pair[0] < pair[1]));
    for k in even_knots(5) {
        assert!(analysed.knots.contains(&k), "even knot {k} stays");
    }
}

#[test]
fn a_slab_off_the_lattice_phase_still_brackets_every_enclosure_end() {
    // The lattice shifted 0.06 m along x and the path 3.3 m: no end lands
    // on a round t, and the first layer sits 0.06 m past the start, nearer
    // than the outside distance, so the first terminus is its outside knot.
    let probes = lattice(DVec3::new(-1.94, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(
        vec![slab()],
        &[DVec3::ZERO, DVec3::new(3.3, 0.0, 0.0)],
        None,
    );
    let poses = placed(&slab, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&slab, &poses, &probes, 1.0);
    assert!(ends >= 8, "{ends}");
    assert!(geometry_count(&poses) > 0);
}

#[test]
fn a_two_brush_mover_brackets_each_brush_and_shares_the_gap_between_them() {
    // Two slabs 1.5 outside distances apart along x: each probe they pass
    // is enclosed twice, with a gap shorter than two outside distances, so
    // both outside knots sit at the gap's middle and merge.
    let gap = 1.5 * OUTSIDE_KNOT_DISTANCE_M;
    let brushes = vec![
        slab(),
        box_brush(
            DVec3::new(-0.2 - gap, 0.0, 0.0),
            DVec3::new(-0.1 - gap, 3.0, 3.0),
        ),
    ];
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(brushes, &[DVec3::ZERO, DVec3::new(3.0, 0.0, 0.0)], None);
    let poses = placed(&slab, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&slab, &poses, &probes, 1.0);
    assert!(ends >= 12, "{ends}");
    // Per layer the slab pair crosses whole: four inside knots, two outside
    // the pair and one shared in the gap.
    let analysed = &poses.analysed[0];
    let crossed = 3;
    assert_eq!(analysed.knot_counts.geometry, crossed * 7);
}

#[test]
fn a_seam_between_two_touching_brushes_places_no_knot_inside_the_mover() {
    // Two 0.1 m slabs stacked along the travel, touching at x = −0.1: the
    // inset leaves each probe unenclosed for 2 mm of travel at the seam, but
    // it never leaves the solid there, so each layer gets the four knots of
    // one 0.2 m slab and none at the seam.
    let brushes = vec![
        slab(),
        box_brush(DVec3::new(-0.2, 0.0, 0.0), DVec3::new(-0.1, 3.0, 3.0)),
    ];
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(brushes, &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)], None);
    let poses = placed(&slab, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&slab, &poses, &probes, 1.0);
    assert_no_geometry_knot_in_a_band(&slab, &poses, &probes);
    assert_eq!(ends, 4 * 9 * 2, "two ends per probe of each crossed layer");
    assert_eq!(poses.analysed[0].knot_counts.geometry, 4 * 4);
}

#[test]
fn a_bent_two_segment_path_brackets_enclosure_ends_on_both_legs() {
    // A 0.4 m post 3 m tall moving 2 m along +x, then 2 m along +z: it
    // crosses probe columns on both legs, and the corner joins its legs.
    let post = box_brush(DVec3::new(-0.2, 0.0, -0.2), DVec3::new(0.2, 3.0, 0.2));
    // Columns at whole x and z: the post leaves (0, 0) and crosses (1, 0) on
    // the first leg, turns the corner inside (2, 0), crosses (2, 1) and
    // arrives over (2, 2).
    let probes = lattice(DVec3::new(-1.0, -1.5, -1.0), [5, 7, 5]);
    let (post, waypoints) = on_path(
        vec![post],
        &[
            DVec3::ZERO,
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 2.0),
        ],
        None,
    );
    let poses = placed(&post, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&post, &poses, &probes, 1.0);
    // Per probe row: one end leaving (0, 0), two at (1, 0), two across the
    // corner at (2, 0), two at (2, 1) and one arriving at (2, 2).
    assert_eq!(ends, 3 * 8);
    assert!(geometry_count(&poses) > 0);
}

#[test]
fn a_ramped_movers_geometry_knots_are_its_unramped_ones_and_map_through_the_ramp() {
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let path = [DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)];
    let (plain, waypoints) = on_path(vec![slab()], &path, None);
    let (mut ramped, _) = on_path(vec![slab()], &path, None);
    (ramped.light_ramp_start, ramped.light_ramp_end) = (0.3, 0.8);
    let plain_poses = placed(&plain, &waypoints, &probes);
    let ramped_poses = placed(&ramped, &waypoints, &probes);
    assert_every_enclosure_end_is_bracketed(&ramped, &ramped_poses, &probes, 1.0);
    let knots = &ramped_poses.analysed[0].knots;
    assert_eq!(
        knots, &plain_poses.analysed[0].knots,
        "knots stay path fractions t"
    );
    let records = MoverRecords::new(std::slice::from_ref(&ramped), &ramped_poses);
    let effective = records
        .get(0)
        .expect("the mover's record")
        .effective_knots();
    // Every knot inside the ramp maps to ramp(t); those squeezed onto
    // either end are never read.
    let inside_ramp: Vec<f32> = knots
        .iter()
        .copied()
        .filter(|&t| t > 0.3 && t < 0.8)
        .collect();
    assert!(inside_ramp.len() > 4, "geometry knots fall inside the ramp");
    for t in inside_ramp {
        let pose = knots.iter().position(|&k| k == t).expect("a knot") as u32;
        let knot = effective
            .iter()
            .find(|knot| knot.pose == pose)
            .unwrap_or_else(|| panic!("knot {t} is read"));
        assert_eq!(knot.t, ramped_knot(t, 0.3, 0.8));
    }
}

#[test]
fn an_authored_light_poses_places_its_even_poses_and_no_geometry_knot() {
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(
        vec![slab()],
        &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)],
        Some(5),
    );
    let poses = placed(&slab, &waypoints, &probes);
    let analysed = &poses.analysed[0];
    assert_eq!(analysed.knots, even_knots(5));
    assert_eq!(
        analysed.knot_counts,
        KnotCounts {
            even: 5,
            geometry: 0
        }
    );
    // `light_poses 2` stays the termini alone.
    let (two, waypoints) = on_path(
        vec![self::slab()],
        &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)],
        Some(2),
    );
    let poses = placed(&two, &waypoints, &probes);
    assert_eq!(poses.analysed[0].knots, vec![0.0, 1.0]);
    assert_eq!(poses.analysed[0].knot_counts, KnotCounts::TERMINI);
}

#[test]
fn a_path_past_the_cap_warns_about_its_even_poses_and_keeps_every_geometry_knot() {
    let capture = LogCapture::start();
    // 20.25 m along +x, probe layers at x 0.5 … 4.5 over its first metres:
    // 22 even poses wanted, 16 baked, and four geometry knots for each of
    // the five layers the slab crosses, none counted against the cap.
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(
        vec![slab()],
        &[DVec3::ZERO, DVec3::new(20.25, 0.0, 0.0)],
        None,
    );
    let poses = placed(&slab, &waypoints, &probes);
    assert_every_enclosure_end_is_bracketed(&slab, &poses, &probes, 1.0);
    let analysed = &poses.analysed[0];
    let counts = analysed.knot_counts;
    assert_eq!(counts.geometry, 5 * 4);
    assert_eq!(
        analysed.poses.len(),
        (counts.even + counts.geometry) as usize
    );
    assert!(analysed.poses.len() > AUTO_POSE_CAP as usize);
    // An even knot leaves only where it merged into a geometry knot.
    let tolerance = KNOT_MERGE_TOLERANCE_M / 20.25;
    for even in even_knots(AUTO_POSE_CAP) {
        if !analysed.knots.contains(&even) {
            assert!(
                analysed
                    .knots
                    .iter()
                    .any(|&g| (f64::from(g) - f64::from(even)).abs() <= tolerance),
                "even knot {even} left with no geometry knot beside it"
            );
        }
    }
    capture.assert_logged_once(log::Level::Warn, "kinematic_mover 'slab'");
    capture.assert_logged_once(log::Level::Warn, "wants 22 even poses");
    capture.assert_logged_once(log::Level::Warn, "baking 16 even poses");
}

#[test]
fn a_still_or_unbounded_probe_set_places_no_geometry_knot() {
    // A path with no length, and a map with no probes, place nothing.
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (still, waypoints) = on_path(vec![slab()], &[DVec3::ONE, DVec3::ONE], None);
    let poses = placed(&still, &waypoints, &probes);
    assert_eq!(poses.analysed[0].knots, vec![0.0, 1.0]);
    let (moving, waypoints) = on_path(
        vec![slab()],
        &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)],
        None,
    );
    let poses = placed(&moving, &waypoints, &ProbeGridLayout::no_probes());
    assert_eq!(poses.analysed[0].knots, even_knots(5));
}

#[test]
fn a_slab_crossed_at_a_slant_gets_its_outside_knots_one_unit_of_travel_out() {
    // A slab 0.1 m thick along x and 40 m square, moving 4 m along
    // (3, 0, 1)/√10: its faces cross the probe layers at x 0.5 … 3.5 at
    // cos θ = 3/√10. Every probe of a layer shares its crossing, so each
    // knot sits on its target: one outside distance of travel out, well
    // clear of the band at this slant.
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let wide = box_brush(DVec3::new(-0.1, -20.0, -20.0), DVec3::new(0.0, 20.0, 20.0));
    let direction = DVec3::new(3.0, 0.0, 1.0).normalize();
    let (slab, waypoints) = on_path(vec![wide], &[DVec3::ZERO, direction * 4.0], None);
    let poses = placed(&slab, &waypoints, &probes);
    let slant = 3.0 / 10.0_f64.sqrt();
    let ends = assert_every_enclosure_end_is_bracketed(&slab, &poses, &probes, slant);
    assert_no_geometry_knot_in_a_band(&slab, &poses, &probes);
    assert!(
        ends >= 4 * 2 * 49,
        "both ends of four crossed layers: {ends}"
    );
    // An end sits the enclosing inset inside the face, so at each crossed
    // layer's outside knots the probe lies the outside distance's share
    // along x less that inset off the face: ahead of the leading face
    // (x = offset) before the slab arrives, behind the trailing one
    // (x = offset − 0.1) after it.
    let analysed = &poses.analysed[0];
    let travel = PathTravel::new(&analysed.path);
    let faces: Vec<f64> = analysed
        .knots
        .iter()
        .map(|&t| travel.mid_offset(t).x)
        .collect();
    for layer in [0.5_f64, 1.5, 2.5, 3.5] {
        let want =
            OUTSIDE_KNOT_DISTANCE_M * slant - enclosure_inset(Vec3::new(layer as f32, 0.5, 0.5));
        let off = |distance: f64| (distance - want).abs() <= SLOP_M;
        assert!(
            faces.iter().any(|&x| off(layer - x)),
            "layer x {layer}: no knot {want:.5} m ahead of the leading face; faces at {faces:?}"
        );
        assert!(
            faces.iter().any(|&x| off(x - 0.1 - layer)),
            "layer x {layer}: no knot {want:.5} m behind the trailing face; faces at {faces:?}"
        );
    }
}

#[test]
fn a_bevelled_face_on_an_axis_path_keeps_every_knot_on_its_side_of_the_band() {
    // A plate 0.1 m thick whose faces lean 60° off the travel (normal
    // (0.5, √3/2, 0)), moving 4 m along +x: each face meets a probe at
    // cos θ = 0.5, so a millimetre along the face is two of travel.
    let normal = DVec3::new(0.5, 0.75_f64.sqrt(), 0.0);
    let reach = 1.5 * 3.0_f64.sqrt();
    let plate = brush(
        &[
            (normal, 0.0),
            (-normal, 0.1),
            (DVec3::Y, 1.5),
            (DVec3::NEG_Y, 1.5),
            (DVec3::Z, 3.0),
            (DVec3::NEG_Z, 0.0),
        ],
        DVec3::new(-0.2 - reach, -1.5, 0.0),
        DVec3::new(reach, 1.5, 3.0),
    );
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (plate, waypoints) = on_path(vec![plate], &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)], None);
    let poses = placed(&plate, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&plate, &poses, &probes, 0.5);
    assert!(ends > 0, "the plate crosses probes");
    assert!(geometry_count(&poses) > 0);
}

#[test]
fn a_seam_split_along_a_diagonal_joins_even_where_its_planes_leave_a_hair_between() {
    // A 0.3 m box split into two wedges along x + z = −0.25, the shared face
    // at 45° to the travel along +x. The second wedge's plane sits 1e-12 m
    // off the first's, as `f32` map planes leave a sloped shared face: the
    // probe is in neither brush for a hair's width of travel. It never
    // leaves the band there, so each crossed layer gets the four knots of
    // one box and none at the seam.
    let diagonal = DVec3::new(1.0, 0.0, 1.0).normalize();
    let split = -0.25 / 2.0_f64.sqrt();
    let (min, max) = (DVec3::new(-0.9, 0.0, 0.35), DVec3::new(-0.6, 3.0, 0.65));
    let sides = [(DVec3::Y, max.y), (DVec3::NEG_Y, -min.y)];
    let lower = brush(
        &[
            &sides[..],
            &[
                (DVec3::NEG_X, -min.x),
                (DVec3::NEG_Z, -min.z),
                (diagonal, split),
            ],
        ]
        .concat(),
        min,
        max,
    );
    let upper = brush(
        &[
            &sides[..],
            &[
                (DVec3::X, max.x),
                (DVec3::Z, max.z),
                (-diagonal, -split - 1.0e-12),
            ],
        ]
        .concat(),
        min,
        max,
    );
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (wedges, waypoints) = on_path(
        vec![lower, upper],
        &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)],
        None,
    );
    let poses = placed(&wedges, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&wedges, &poses, &probes, 1.0);
    assert_no_geometry_knot_in_a_band(&wedges, &poses, &probes);
    // Layers x −0.5 … 2.5 cross whole, at the one z layer the box spans and
    // three y layers.
    assert_eq!(ends, 4 * 3 * 2, "two ends per probe of each crossed layer");
    assert_eq!(geometry_count(&poses), 4 * 4);
}

#[test]
fn a_face_resting_just_short_of_a_probe_layer_at_a_terminus_lets_the_terminus_hold_it() {
    // The slab's leading face starts 1.5 mm short of layer x 0.5, inside its
    // lift band, and its trailing face ends 2.5 mm past layer x 2.5, within
    // the band and its side guard. Neither side has room for an outside
    // knot clear of the band, so each terminus holds it: those layers get
    // three knots, the layer between four.
    let face = 0.5 - 0.0015;
    let slab = box_brush(DVec3::new(face - 0.1, 0.0, 0.0), DVec3::new(face, 3.0, 3.0));
    let length = 2.5 + 0.0025 - (face - 0.1);
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(
        vec![slab],
        &[DVec3::ZERO, DVec3::new(length, 0.0, 0.0)],
        None,
    );
    let poses = placed(&slab, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&slab, &poses, &probes, 1.0);
    assert_no_geometry_knot_in_a_band(&slab, &poses, &probes);
    assert_eq!(ends, 3 * 9 * 2, "two ends per probe of each crossed layer");
    assert_eq!(geometry_count(&poses), 3 + 4 + 3);
}

#[test]
fn two_brushes_a_band_apart_keep_their_inside_knots_and_place_no_outside_knot_between() {
    // Two slabs 2 mm apart along the travel: between them each probe stays
    // within a millimetre of a face, inside its lift band, so no outside
    // knot goes in the gap. The gap leaves the solid, so it is no seam:
    // each slab keeps an inside knot at its end beside the gap, and each
    // layer gets six knots.
    let brushes = vec![
        slab(),
        box_brush(DVec3::new(-0.202, 0.0, 0.0), DVec3::new(-0.102, 3.0, 3.0)),
    ];
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (pair, waypoints) = on_path(brushes, &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)], None);
    let poses = placed(&pair, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&pair, &poses, &probes, 1.0);
    assert_no_geometry_knot_in_a_band(&pair, &poses, &probes);
    assert_eq!(ends, 4 * 9 * 4, "four ends per probe of each crossed layer");
    assert_eq!(geometry_count(&poses), 4 * 6);
}

#[test]
fn a_brush_grazing_a_probe_keeps_another_brushs_outside_knot_out_of_its_band() {
    // The mover travels 2 m along −x. Slab A (x 0.50–0.60) encloses the
    // probe at the origin for t 0.25–0.30. Brush B (x 0.45–0.49) passes
    // 10 mm ahead of it with its +y face on the probe's layer, so it never
    // encloses the probe, yet holds it in B's band for t 0.2235–0.2465,
    // where one outside distance before A's start (t ≈ 0.2378) lands. The
    // outside knot goes to the clear stretch between B's band and A's.
    let a = box_brush(DVec3::new(0.50, -1.5, -1.5), DVec3::new(0.60, 1.5, 1.5));
    let b = box_brush(DVec3::new(0.45, -1.5, -1.5), DVec3::new(0.49, 0.0, 1.5));
    let probes = lattice(DVec3::new(-2.0, -2.0, -2.0), [5, 5, 5]);
    let (mover, waypoints) = on_path(vec![a, b], &[DVec3::ZERO, DVec3::new(-2.0, 0.0, 0.0)], None);
    let poses = placed(&mover, &waypoints, &probes);
    let ends = assert_every_enclosure_end_is_bracketed(&mover, &poses, &probes, 1.0);
    assert!(ends > 0);
    let analysed = &poses.analysed[0];
    let origin = Vec3::ZERO;
    let before: Vec<f32> = analysed
        .knots
        .iter()
        .copied()
        .filter(|&t| t > 0.2465 && t < 0.25)
        .collect();
    assert!(
        before.iter().any(|&t| {
            let k = analysed
                .knots
                .iter()
                .position(|&knot| knot == t)
                .expect("a knot");
            clear_of_band(&analysed.poses[k], origin)
        }),
        "an outside knot clear of both bands lies between B's band and A: {:?}",
        analysed.knots
    );
}

#[test]
fn a_shallow_ramp_keeps_its_knots_one_unit_of_travel_out_and_its_inside_knot_near_a_terminus() {
    // A slab 0.1 m thick and 40 m wide rising 0.4 m over 4 m of run, so its
    // faces cross probe layers at about 1:10. The band's clearance along
    // the face is ten times as long in travel, but the tuned distances stay
    // in travel: the outside knot sits where the probe first clears the
    // band, about 40 mm of travel out, not 1 unit along the face (about
    // 255 mm), and the inside knot about 10 mm in, not 100 mm. The slab's
    // top starts 0.5 mm above layer y −1, inside the face but short of the
    // enclosing inset, so that layer's enclosure starts within the side
    // guard's travel of the first terminus, and still gets its inside knot.
    let top = -1.0 + 0.0005;
    let ramp = box_brush(
        DVec3::new(-20.0, top - 0.1, -20.0),
        DVec3::new(20.0, top, 20.0),
    );
    let probes = lattice(DVec3::new(-2.0, -2.0, -2.0), [5, 5, 5]);
    let (mover, waypoints) = on_path(vec![ramp], &[DVec3::ZERO, DVec3::new(4.0, 0.4, 0.0)], None);
    let poses = placed(&mover, &waypoints, &probes);
    let slant = 0.4 / 4.0_f64.hypot(0.4);
    let ends = assert_every_enclosure_end_is_bracketed(&mover, &poses, &probes, slant);
    assert_eq!(ends, 25 * 2, "both ends of every probe of layer y −1");
    let analysed = &poses.analysed[0];
    let travel = PathTravel::new(&analysed.path);
    let length = f64::from(travel.length());
    // The enclosure: from where the top is the inset above the layer, to
    // where the bottom is.
    let inset = enclosure_inset(Vec3::new(0.0, -1.0, 0.0));
    let (start, end) = ((inset - 0.0005) / 0.4, (0.1 - 0.0005 - inset) / 0.4);
    let probe = Vec3::new(0.0, -1.0, 0.0);
    let travel_from = |t: f32, from: f64| (f64::from(t) - from).abs() * length;
    let inside_start = analysed
        .knots
        .iter()
        .copied()
        .enumerate()
        .filter(|&(k, t)| f64::from(t) > start && analysed.poses[k].encloses(probe))
        .map(|(_, t)| travel_from(t, start))
        .fold(f64::INFINITY, f64::min);
    assert!(
        inside_start <= 0.015,
        "inside knot {inside_start:.4} m of travel past the start"
    );
    let outside_end = analysed
        .knots
        .iter()
        .copied()
        .filter(|&t| f64::from(t) > end)
        .map(|t| travel_from(t, end))
        .fold(f64::INFINITY, f64::min);
    assert!(
        (OUTSIDE_KNOT_DISTANCE_M..=0.045).contains(&outside_end),
        "outside knot {outside_end:.4} m of travel past the end"
    );
}

/// A lift car: a floor slab (y 0.4–0.5) and a ceiling slab (y 2.25–2.35)
/// reaching past a wall (x 0.9–1.0) to x 1.2. Probe column x 1 of a lattice
/// from −2 sits on the wall's outer face.
fn lift_car() -> Vec<BrushVolume> {
    let reach = |y0: f64| box_brush(DVec3::new(0.5, y0, -1.5), DVec3::new(1.2, y0 + 0.1, 1.5));
    let wall = box_brush(DVec3::new(0.9, 0.5, -1.5), DVec3::new(1.0, 2.25, 1.5));
    vec![reach(0.4), wall, reach(2.25)]
}

#[test]
fn a_probe_grazing_a_lift_wall_keeps_knots_at_the_floor_and_ceiling_it_passes() {
    // A lift car travelling 3 m down: a floor slab (y 0.4–0.5) and a ceiling
    // slab (y 2.25–2.35) reach past the wall (x 0.9–1.0) to x 1.2. The
    // ceiling sits off the floor's whole-metre phase, so no other probe
    // layer's crossing lands on this one's. The probe
    // column at x 1 sits on the wall's outer face, inside its band the whole
    // way between floor and ceiling, but outside its solid: the floor and
    // ceiling are two enclosures, and each keeps its inside knot at the end
    // that faces the other.
    // Only the probe column at x 1 lies under the floor and ceiling, so no
    // other column's knots stand in for its own.
    let probes = lattice(DVec3::new(-2.0, -2.0, -2.0), [5, 5, 5]);
    let (car, waypoints) = on_path(lift_car(), &[DVec3::ZERO, DVec3::new(0.0, -3.0, 0.0)], None);
    let poses = placed(&car, &waypoints, &probes);
    assert_every_enclosure_end_is_bracketed(&car, &poses, &probes, 1.0);
    let analysed = &poses.analysed[0];
    let travel = PathTravel::new(&analysed.path);
    let probe = Vec3::new(1.0, 0.0, 0.0);
    // The floor's top passes y 0 at a drop of 0.5 m, the ceiling's bottom at
    // 2.25 m: each end gets a knot enclosing the probe just inside it.
    for (drop, inward) in [(0.5_f64, -1.0_f64), (2.25, 1.0)] {
        let held = analysed.knots.iter().enumerate().any(|(k, &t)| {
            let travelled = -travel.mid_offset(t).y;
            let depth = inward * (travelled - drop);
            depth > 0.0 && depth < 0.04 && analysed.poses[k].encloses(probe)
        });
        assert!(
            held,
            "no inside knot at the {drop} m end; knots {:?}",
            analysed.knots
        );
    }
}

#[test]
fn an_automatic_count_whose_geometry_poses_pass_the_budget_is_refused_by_name_before_resolve() {
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(
        vec![slab()],
        &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)],
        None,
    );
    let movers = std::slice::from_ref(&slab);
    let textures = TextureNamesSection { names: Vec::new() };
    let mut poses = MoverPoses::resolve(movers, &waypoints);
    // Before placement only authored counts are priced: an automatic mover
    // passes even a zero budget there.
    poses
        .admit_pose_counts(movers, &textures, 0)
        .expect("an automatic count waits for placement");
    poses
        .place_poses(movers, SPACING, &probes)
        .expect("the mover places");
    let analysed = &poses.analysed[0];
    let counts = analysed.knot_counts;
    assert!(counts.geometry > 0, "the slab crosses probe layers");
    let count = analysed.poses.len() as u64;
    let per_pose = pose_held_bytes(&slab, analysed.pose(Terminus::First), &textures);
    let total = per_pose * count;
    // Room for the even poses alone: the geometry poses carry it past.
    let budget = per_pose * u64::from(counts.even);
    let error = poses
        .admit_placed_poses(movers, &textures, budget)
        .expect_err("the geometry poses pass the budget")
        .to_string();
    for named in [
        "mover poses' working set refused before the SH base gate",
        "even and geometry poses",
        "kinematic_mover 'slab'",
        &format!("({count} poses, {total} bytes)"),
        &format!("budget of {budget} bytes"),
        "`light_poses`",
        "--working-set-max-size",
    ] {
        assert!(error.contains(named), "{named:?} in {error}");
    }
    poses
        .admit_placed_poses(movers, &textures, total)
        .expect("every pose fits a budget of exactly their bytes");
}

/// `brushes` on a straight path `length` m along +x with `light_poses
/// count`, placed over the shared lattice (layers at x 0.5, 1.5, …).
fn authored(
    brushes: Vec<BrushVolume>,
    length: f64,
    count: u32,
) -> (MapKinematicMover, MoverPoses, ProbeGridLayout) {
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (mover, waypoints) = on_path(
        brushes,
        &[DVec3::ZERO, DVec3::new(length, 0.0, 0.0)],
        Some(count),
    );
    let poses = placed(&mover, &waypoints, &probes);
    (mover, poses, probes)
}

/// The probes of layer x 1.5 the 3 m square slab faces cover.
fn layer_one_and_a_half() -> Vec<Vec3> {
    let mut probes = Vec::new();
    for y in [0.5, 1.5, 2.5] {
        for z in [0.5, 1.5, 2.5] {
            probes.push(Vec3::new(1.5, y, z));
        }
    }
    probes
}

/// For an authored count's placed poses: every knot but pose `moved` is the
/// even knot, bit for bit, and pose `moved` lies `metres` of travel from its
/// even knot (positive ahead), within the `f32` rounding of t; no pose
/// holds a probe in its band. Returns pose `moved`.
fn assert_moved<'p>(
    mover: &MapKinematicMover,
    poses: &'p MoverPoses,
    probes: &ProbeGridLayout,
    count: u32,
    moved: usize,
    metres: f64,
) -> &'p Pose {
    let analysed = &poses.analysed[0];
    let even = even_knots(count);
    assert_eq!(
        poses_in_band(analysed, mover, &even, probes, SPACING)
            .iter()
            .map(|band| band.pose)
            .collect::<Vec<_>>(),
        vec![moved],
        "only pose {moved} of the even count sits in a band"
    );
    assert_eq!(analysed.knots.len(), count as usize);
    for (k, (&knot, &even)) in analysed.knots.iter().zip(&even).enumerate() {
        if k != moved {
            assert_eq!(knot.to_bits(), even.to_bits(), "pose {k} keeps its knot");
        }
    }
    let length = f64::from(PathTravel::new(&analysed.path).length());
    let travelled = f64::from(analysed.knots[moved] - even[moved]) * length;
    assert!(
        (travelled - metres).abs() < SLOP_M / 10.0,
        "pose {moved} moved {travelled:.6} m, not {metres:.6} m"
    );
    assert!(
        poses_in_band(analysed, mover, &analysed.knots, probes, SPACING).is_empty(),
        "no placed pose sits in a band: {:?}",
        analysed.knots
    );
    &analysed.poses[moved]
}

#[test]
fn an_authored_pose_within_a_millimetre_of_a_probe_layer_moves_the_least_travel_out_of_its_band() {
    use super::geometry_knots::{SIDE_GUARD_M, lift_band};
    let capture = LogCapture::start();
    // The probe of the layer farthest from the origin sets the band's edge.
    let far = Vec3::new(1.5, 2.5, 2.5);
    // `light_poses 5`: pose 2 parks the slab's leading face 0.5 mm past layer
    // x 1.5, short of the enclosing inset, so the layer sits in the band.
    // Ahead, the slab encloses it by the inset and the guard 1.5 mm on;
    // behind, it is clear of the lift band 3.5 mm back. It moves ahead.
    let ahead = 0.0005;
    let (slab, poses, probes) = authored(vec![slab()], 2.0 * (1.5 + ahead), 5);
    let pose = assert_moved(
        &slab,
        &poses,
        &probes,
        5,
        2,
        enclosure_inset(far) + SIDE_GUARD_M - ahead,
    );
    for probe in layer_one_and_a_half() {
        assert!(pose.encloses(probe), "the moved pose encloses {probe}");
    }
    capture.assert_logged_once(log::Level::Info, "`light_poses` pose 2");
    // Pose 2 parks the face 0.9 mm short of the layer: in the lift band.
    // Behind, it clears the band 2.1 mm back; ahead, the slab would enclose
    // it 2.9 mm on. It moves back.
    let short = 0.0009;
    let (slab, poses, probes) = authored(vec![self::slab()], 2.0 * (1.5 - short), 5);
    let pose = assert_moved(
        &slab,
        &poses,
        &probes,
        5,
        2,
        -(lift_band(far) + SIDE_GUARD_M - short),
    );
    for probe in layer_one_and_a_half() {
        assert!(clear_of_band(pose, probe), "the moved pose clears {probe}");
    }
}

#[test]
fn an_authored_pose_on_a_seam_moves_into_one_brush_out_of_the_band() {
    use super::geometry_knots::SIDE_GUARD_M;
    // Two 0.1 m slabs touching at x −0.1. Pose 2 of `light_poses 5` parks
    // the seam 0.5 mm past layer x 1.5: the layer lies inside the mover's
    // solid, but within the inset of the shared face, so neither brush
    // encloses it and its lifted rays start in solid: the band, as at a
    // face. Ahead, the trailing brush encloses it 1.5 mm on; behind, the
    // leading one 2.5 mm back.
    let ahead = 0.0005;
    let brushes = vec![
        slab(),
        box_brush(DVec3::new(-0.2, 0.0, 0.0), DVec3::new(-0.1, 3.0, 3.0)),
    ];
    let (pair, poses, probes) = authored(brushes, 2.0 * (1.6 + ahead), 5);
    let analysed = &poses.analysed[0];
    let even = Pose::new(
        "",
        &pair.brush_volumes,
        PathTravel::new(&analysed.path).mid_offset(even_knots(5)[2]),
    );
    for probe in layer_one_and_a_half() {
        assert!(
            even.contains_by(probe.as_dvec3(), 0.0) && !even.encloses(probe),
            "the even pose holds {probe} in the seam"
        );
    }
    let far = Vec3::new(1.5, 2.5, 2.5);
    let pose = assert_moved(
        &pair,
        &poses,
        &probes,
        5,
        2,
        enclosure_inset(far) + SIDE_GUARD_M - ahead,
    );
    for probe in layer_one_and_a_half() {
        assert!(pose.encloses(probe), "the moved pose encloses {probe}");
    }
}

#[test]
fn a_clean_authored_count_keeps_every_pose_bit_for_bit() {
    let capture = LogCapture::start();
    // Pose 2 of `light_poses 5` parks the leading face 2.5 mm short of
    // layer x 1.5: clear of the lift band by the bake's rule, though within
    // the guard placement keeps a moved pose past. It stays.
    let (slab, poses, probes) = authored(vec![slab()], 2.0 * (1.5 - 0.0025), 5);
    let analysed = &poses.analysed[0];
    let even = even_knots(5);
    assert!(poses_in_band(analysed, &slab, &even, &probes, SPACING).is_empty());
    assert_eq!(
        analysed
            .knots
            .iter()
            .map(|t| t.to_bits())
            .collect::<Vec<_>>(),
        even.iter().map(|t| t.to_bits()).collect::<Vec<_>>()
    );
    assert_eq!(
        analysed.knot_counts,
        KnotCounts {
            even: 5,
            geometry: 0
        }
    );
    let travel = PathTravel::new(&analysed.path);
    for (k, &t) in even.iter().enumerate().take(4).skip(1) {
        let at = Pose::new("", &slab.brush_volumes, travel.mid_offset(t));
        let (placed, expected) = (&analysed.poses[k], &at);
        assert_eq!(placed.bounds.min, expected.bounds.min, "pose {k}");
        assert_eq!(placed.bounds.max, expected.bounds.max, "pose {k}");
        assert_eq!(
            placed.brushes[0].planes, expected.brushes[0].planes,
            "pose {k}"
        );
    }
    for probe in layer_one_and_a_half() {
        assert!(clear_of_band(&analysed.poses[2], probe));
    }
    capture.assert_not_logged(log::Level::Info, "`light_poses` pose");
}

#[test]
fn an_authored_count_too_dense_to_clear_a_band_is_refused_by_name() {
    // `light_poses 1001` over 1 m: poses 1 mm apart, several inside the
    // ~5 mm guarded band at each face crossing layer x 0.5. No end of the
    // band lies between a band pose's neighbours, so the build stops rather
    // than drop, reorder or stack poses.
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, waypoints) = on_path(
        vec![slab()],
        &[DVec3::ZERO, DVec3::new(1.0, 0.0, 0.0)],
        Some(1001),
    );
    let mut poses = MoverPoses::resolve(std::slice::from_ref(&slab), &waypoints);
    let error = poses
        .place_poses(std::slice::from_ref(&slab), SPACING, &probes)
        .expect_err("no clean spot between neighbours")
        .to_string();
    for named in [
        "kinematic_mover 'slab'",
        "`light_poses` pose",
        "within the band of a face or seam",
        "neighbouring poses",
        "Set a lower `light_poses` that leaves this pose room outside that stretch",
        "set it to 2 to bake the ends alone",
        "remove it for automatic placement",
    ] {
        assert!(error.contains(named), "{named:?} in {error}");
    }
}

/// How far a grazing face runs off a probe layer, in metres: inside the
/// lift band (about 2 mm), outside the probe.
const GRAZE_M: f64 = 0.0015;

/// A plate 3.2 m long along x, 3 m deep and just under 0.5 m tall: its top
/// face runs [`GRAZE_M`] under probe layer y 0.5 the whole way, and no probe
/// layer lies inside it, so it encloses none.
fn grazing_plate() -> BrushVolume {
    box_brush(
        DVec3::new(-3.0, 0.0, 0.0),
        DVec3::new(0.2, 0.5 - GRAZE_M, 3.0),
    )
}

/// The kind of each mid pose among `knots` that holds a probe in a band.
fn band_kinds(
    analysed: &AnalysedMover,
    mover: &MapKinematicMover,
    knots: &[f32],
    probes: &ProbeGridLayout,
) -> Vec<(usize, BandKind)> {
    poses_in_band(analysed, mover, knots, probes, SPACING)
        .iter()
        .map(|band| (band.pose, band.kind))
        .collect()
}

fn bits(knots: &[f32]) -> Vec<u32> {
    knots.iter().map(|t| t.to_bits()).collect()
}

// Regression: a face running along a probe layer kept a probe in band over
// the whole trip, and every authored count of 3 or more was refused.
#[test]
fn a_face_running_along_a_probe_layer_warns_once_and_moves_no_pose() {
    let capture = LogCapture::start();
    // Over 4 m, probes of layer y 0.5 at x −1.5 … 3.5 sit 1.5 mm over the
    // plate's top from t 0 to t 1. Every authored mid pose holds some in the
    // band, by a graze only: it keeps its even knot.
    let (plate, poses, probes) = authored(vec![grazing_plate()], 4.0, 5);
    let analysed = &poses.analysed[0];
    assert_eq!(bits(&analysed.knots), bits(&even_knots(5)));
    assert_eq!(
        band_kinds(analysed, &plate, &analysed.knots, &probes),
        vec![
            (1, BandKind::Graze),
            (2, BandKind::Graze),
            (3, BandKind::Graze)
        ],
    );
    capture.assert_not_logged(log::Level::Info, "`light_poses` pose");
    capture.assert_logged_once(log::Level::Warn, "[MoverLight] kinematic_mover 'slab'");
    for named in [
        "runs along 18 lighting probe(s)",
        "1.5 mm off the face",
        "over t 0.000 to 1.000 (4.00 m of travel)",
        "bake part of the mover's solid into those probes",
        "Move that face at least 3.0 mm off the probe layer",
    ] {
        capture.assert_logged_once(log::Level::Warn, named);
    }
    // Automatic placement places the same even poses, no geometry pose, and
    // warns the same way.
    capture.clear();
    let (plate, waypoints) = on_path(
        vec![grazing_plate()],
        &[DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0)],
        None,
    );
    let poses = placed(&plate, &waypoints, &probes);
    assert_eq!(bits(&poses.analysed[0].knots), bits(&even_knots(5)));
    assert_eq!(geometry_count(&poses), 0);
    capture.assert_logged_once(log::Level::Warn, "[MoverLight] kinematic_mover 'slab'");
    capture.assert_logged_once(log::Level::Warn, "runs along 18 lighting probe(s)");
}

// Regression: mover-setpiece's big room rests with a face on a probe layer
// and rises away from it; the probes it leaves read as a graze and warned.
#[test]
fn a_face_leaving_a_probe_layer_it_rests_on_at_a_terminus_is_a_crossing_and_never_warns() {
    let capture = LogCapture::start();
    // The slab's trailing face rests on layer x 1.5 at the first terminus
    // and moves 1 m away along +x: the layer is in its band only for the
    // first millimetres, and the slab would enclose it just before t 0.
    let slab = box_brush(DVec3::new(1.5, 0.0, 0.0), DVec3::new(1.6, 3.0, 3.0));
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    for light_poses in [None, Some(5)] {
        let (slab, waypoints) = on_path(
            vec![slab.clone()],
            &[DVec3::ZERO, DVec3::new(1.0, 0.0, 0.0)],
            light_poses,
        );
        let poses = placed(&slab, &waypoints, &probes);
        // A pose a millimetre out holds the layer in its band, as a
        // crossing, which an authored pose would move out of.
        assert_eq!(
            band_kinds(&poses.analysed[0], &slab, &[0.0, 0.001, 1.0], &probes),
            vec![(1, BandKind::Crossing)],
        );
    }
    capture.assert_not_logged(log::Level::Warn, "runs along");
}

#[test]
fn a_pose_crossing_one_probe_while_grazing_another_moves_out_of_the_crossing_only() {
    use super::geometry_knots::SIDE_GUARD_M;
    let capture = LogCapture::start();
    // The grazing plate, and a slab above it (y 1–3) whose leading face pose
    // 2 of `light_poses 5` parks 0.5 mm past layer x 1.5: there the slab
    // crosses probes y 1.5 and 2.5 of that layer while the plate grazes
    // probe y 0.5. It moves ahead into the slab, as without the plate.
    let ahead = 0.0005;
    let upper = box_brush(DVec3::new(-0.1, 1.0, 0.0), DVec3::new(0.0, 3.0, 3.0));
    let (pair, poses, probes) = authored(vec![grazing_plate(), upper], 2.0 * (1.5 + ahead), 5);
    let analysed = &poses.analysed[0];
    let even = even_knots(5);
    assert_eq!(
        band_kinds(analysed, &pair, &even, &probes),
        vec![
            (1, BandKind::Graze),
            (2, BandKind::Crossing),
            (3, BandKind::Graze)
        ],
    );
    for k in [0, 1, 3, 4] {
        assert_eq!(analysed.knots[k].to_bits(), even[k].to_bits(), "pose {k}");
    }
    let length = f64::from(PathTravel::new(&analysed.path).length());
    let travelled = f64::from(analysed.knots[2] - even[2]) * length;
    let want = enclosure_inset(Vec3::new(1.5, 2.5, 2.5)) + SIDE_GUARD_M - ahead;
    assert!(
        (travelled - want).abs() < SLOP_M / 10.0,
        "pose 2 moved {travelled:.6} m, not {want:.6} m"
    );
    for y in [1.5, 2.5] {
        for z in [0.5, 1.5, 2.5] {
            let probe = Vec3::new(1.5, y, z);
            assert!(analysed.poses[2].encloses(probe), "{probe}");
        }
    }
    // The moved pose still holds the grazed probe in its band: that is left
    // for the warning.
    assert_eq!(
        band_kinds(analysed, &pair, &analysed.knots, &probes),
        vec![
            (1, BandKind::Graze),
            (2, BandKind::Graze),
            (3, BandKind::Graze)
        ],
    );
    capture.assert_logged_once(log::Level::Info, "`light_poses` pose 2");
    capture.assert_logged_once(log::Level::Warn, "runs along");
}

#[test]
fn an_authored_count_on_a_lift_moves_out_of_floor_and_ceiling_crossings_and_warns_on_the_wall() {
    use super::geometry_knots::SIDE_GUARD_M;
    let capture = LogCapture::start();
    // `light_poses 7` over the 3 m drop parks poses 1, 3 and 5 where the
    // floor's top passes probe rows y 0, −1 and −2 of column x 1: crossings,
    // each moved back into the floor, its nearer clean end. Every mid pose
    // also holds some probe on the wall's outer face, which the wall never
    // encloses, between the floor and the ceiling: grazes, which move
    // nothing even where they meet the floor's or ceiling's enclosure.
    let probes = lattice(DVec3::new(-2.0, -2.0, -2.0), [5, 5, 5]);
    let (car, waypoints) = on_path(
        lift_car(),
        &[DVec3::ZERO, DVec3::new(0.0, -3.0, 0.0)],
        Some(7),
    );
    let poses = placed(&car, &waypoints, &probes);
    let analysed = &poses.analysed[0];
    let even = even_knots(7);
    assert_eq!(
        band_kinds(analysed, &car, &even, &probes),
        vec![
            (1, BandKind::Crossing),
            (2, BandKind::Graze),
            (3, BandKind::Crossing),
            (4, BandKind::Graze),
            (5, BandKind::Crossing),
        ],
    );
    for k in [0, 2, 4, 6] {
        assert_eq!(analysed.knots[k].to_bits(), even[k].to_bits(), "pose {k}");
    }
    for (k, row) in [(1, 0.0), (3, -1.0), (5, -2.0)] {
        let travelled = f64::from(analysed.knots[k] - even[k]) * 3.0;
        let want = -(enclosure_inset(Vec3::new(1.0, row, 1.0)) + SIDE_GUARD_M);
        assert!(
            (travelled - want).abs() < SLOP_M / 10.0,
            "pose {k} moved {travelled:.6} m, not {want:.6} m"
        );
        assert!(analysed.poses[k].encloses(Vec3::new(1.0, row, 0.0)));
        capture.assert_logged_once(log::Level::Info, &format!("`light_poses` pose {k} "));
    }
    assert!(
        band_kinds(analysed, &car, &analysed.knots, &probes)
            .iter()
            .all(|&(_, kind)| kind == BandKind::Graze),
        "no placed pose holds a crossed probe: {:?}",
        analysed.knots
    );
    capture.assert_logged_once(log::Level::Warn, "[MoverLight] kinematic_mover 'slab'");
    capture.assert_logged_once(log::Level::Warn, "0.0 mm off the face");
}

/// A slab whose leading face runs from 10 mm short of probe layer x 1.5 to
/// 10 mm past it over a 20 mm path, unplaced: a pose holds the layer in its
/// band from about t 0.4 to 0.55, and the band's guarded ends lie about t
/// 0.35 and 0.6. Returns those ends in metres of travel past the first
/// terminus: clear of the lift band, and enclosed, each by the guard, for
/// the layer probe that needs the most.
fn crossing_a_layer_in_twenty_millimetres() -> (MapKinematicMover, MoverPoses, (f64, f64)) {
    use super::geometry_knots::{SIDE_GUARD_M, lift_band};
    let slab = box_brush(DVec3::new(1.39, 0.0, 0.0), DVec3::new(1.49, 3.0, 3.0));
    let (slab, waypoints) = on_path(
        vec![slab],
        &[DVec3::ZERO, DVec3::new(0.02, 0.0, 0.0)],
        Some(5),
    );
    let poses = MoverPoses::resolve(std::slice::from_ref(&slab), &waypoints);
    let far = Vec3::new(1.5, 2.5, 2.5);
    let ends = (
        0.01 - (lift_band(far) + SIDE_GUARD_M),
        0.01 + enclosure_inset(far) + SIDE_GUARD_M,
    );
    (slab, poses, ends)
}

#[test]
fn a_crossing_pose_whose_nearer_end_a_neighbour_blocks_goes_to_the_farther_end() {
    // Even authored knots never leave a neighbour between a pose and the
    // nearer end of its crossing without that neighbour being in it too, so
    // these knots are set by hand.
    let probes = lattice(DVec3::new(-1.5, -1.5, -1.5), [7, 7, 7]);
    let (slab, poses, (lo, hi)) = crossing_a_layer_in_twenty_millimetres();
    let analysed = &poses.analysed[0];
    let length = f64::from(PathTravel::new(&analysed.path).length());
    let at = |t: f32| f64::from(t) * length;
    let near = |placed: f32, want: f64| (at(placed) - want).abs() < SLOP_M / 10.0;
    // Pose 1 takes the near end behind; pose 2's nearer end is then pose 1's
    // knot, so it goes ahead, short of pose 3.
    let knots = vec![0.0, 0.42, 0.44, 0.70, 1.0];
    let placed =
        clear_authored_knots(analysed, &slab, &probes, SPACING, knots).expect("pose 2 fits ahead");
    assert!(near(placed[1], lo), "pose 1 at {} m", at(placed[1]));
    assert!(near(placed[2], hi), "pose 2 at {} m", at(placed[2]));
    assert_eq!(
        bits(&[placed[0], placed[3], placed[4]]),
        bits(&[0.0, 0.70, 1.0])
    );
    // Pose 2's nearer end lies past pose 3, so it goes behind; pose 3 then
    // goes ahead.
    let knots = vec![0.0, 0.20, 0.53, 0.54, 1.0];
    let placed =
        clear_authored_knots(analysed, &slab, &probes, SPACING, knots).expect("pose 2 fits behind");
    assert!(near(placed[2], lo), "pose 2 at {} m", at(placed[2]));
    assert!(near(placed[3], hi), "pose 3 at {} m", at(placed[3]));
    assert_eq!(
        bits(&[placed[0], placed[1], placed[4]]),
        bits(&[0.0, 0.20, 1.0])
    );
    // Pose 1 blocks the end behind and pose 3 sits short of the end ahead:
    // no clean spot between, so the build stops rather than reorder poses.
    let knots = vec![0.0, 0.42, 0.44, 0.58, 1.0];
    let error = clear_authored_knots(analysed, &slab, &probes, SPACING, knots)
        .expect_err("neither end fits")
        .to_string();
    for named in [
        "kinematic_mover 'slab'",
        "`light_poses` pose 2 at t 0.440000",
        "neighbouring poses at t",
        "Set a lower `light_poses` that leaves this pose room outside that stretch",
        "set it to 2 to bake the ends alone",
        "remove it for automatic placement",
    ] {
        assert!(error.contains(named), "{named:?} in {error}");
    }
}

// The plan's riskiest premise: geometry knot counts stay sane on real maps.
// Placement alone, from the map's own probe grid; no bake.
#[test]
#[ignore = "loads the stress hallway; prints each mover's knot counts: cargo test -p \
            postretro-level-compiler --bin prl-build knot_counts_on_the_reference_maps -- \
            --ignored --nocapture"]
fn knot_counts_on_the_reference_maps() {
    use crate::fixture_pipeline::{fixture_path, load_map};
    for name in [
        "mover-closet",
        "mover-setpiece",
        "enemy-movers",
        "stress-warren-hallway-inspection",
    ] {
        let started = std::time::Instant::now();
        let fixture = load_map(&fixture_path(name));
        let loaded = started.elapsed();
        let spacing = crate::sh_bake::DEFAULT_PROBE_SPACING;
        let layout = fixture.probe_layout(spacing);
        let placing = std::time::Instant::now();
        let poses = fixture.placed_mover_poses(spacing);
        eprintln!(
            "== {name}: loaded in {:.1} s, placed in {:.2} s",
            loaded.as_secs_f64(),
            placing.elapsed().as_secs_f64(),
        );
        let patches = crate::surface_radiance::PatchSet::build(&fixture.geometry);
        let posed = crate::mover_probe_channel::PosedMovers::resolve(
            &poses,
            &fixture.kinematic_movers,
            &fixture.geometry.texture_names,
        )
        .expect("the map's movers pose");
        for (analysed, solids) in poses.analysed.iter().zip(posed.movers()) {
            let travel = PathTravel::new(&analysed.path);
            let near = NearFieldDomain::new(analysed, spacing);
            let domain = near.valid_probes(&layout);
            let domain_patches = near.static_patches(&patches).len();
            let posed_patches = crate::mover_probe_channel::PosedScene::new(
                std::sync::Arc::clone(&solids.solids[0]),
                0,
            )
            .expect("posed sides")
            .patches
            .len();
            // The mid-pose cost model measured on the setpiece and
            // enemy-movers bakes: ~70 µs per gathered static or posed domain
            // patch for the later bounces, plus ~60 µs per domain probe of
            // gather.
            let per_mid_pose =
                70.0e-6 * (domain_patches + posed_patches) as f64 + 60.0e-6 * domain.len() as f64;
            eprintln!(
                "  {}: path {:.2} m, {} brush(es), {} domain probe(s), {} domain + {} posed \
                 patch(es): {} pose(s) = {} even + {} geometry; projected {:.2} s per mid pose, \
                 geometry knots add {:.1} s; knots {:?}",
                analysed.label,
                travel.length(),
                analysed.poses[0].brushes.len(),
                domain.len(),
                domain_patches,
                posed_patches,
                analysed.poses.len(),
                analysed.knot_counts.even,
                analysed.knot_counts.geometry,
                per_mid_pose,
                per_mid_pose * f64::from(analysed.knot_counts.geometry),
                analysed
                    .knots
                    .iter()
                    .map(|t| format!("{t:.4}"))
                    .collect::<Vec<_>>(),
            );
        }
        for skipped in &poses.not_analysed {
            eprintln!("  {}: not analysed ({})", skipped.label, skipped.reason);
        }
    }
}
