// Navmesh slope tests: joins along ramps, recorded steepness, and faces cut into pieces.
// See: context/lib/build_pipeline.md §Navigation bake

use postretro_level_format::blocking_volumes::BlockingVolumeRecord;

use super::tests::geo_from_triangles;
use super::*;

const STEP: f32 = 0.5;
const LEDGE: f32 = 0.55;
pub(super) const CELLS: [f32; 2] = [0.25, 1.0];
/// Turns off the grid's axes, in degrees.
pub(super) const HEADINGS: [f32; 5] = [0.0, 27.0, 45.0, 90.0, 211.0];

/// Default bake inputs, without erosion.
pub(super) fn params(cell_size: f32) -> NavParams {
    NavParams {
        agent_radius: 0.0,
        step_height: STEP,
        cell_size,
        ..NavParams::default()
    }
}

/// A set built in its own frame, ramps climbing toward +X, then turned onto the
/// grid. The grid starts at the set's lowest corner, so a floor far off in that
/// direction places the grid under it.
pub(super) struct Set {
    heading_deg: f32,
    triangles: Vec<[[f32; 3]; 3]>,
}

impl Set {
    fn turned(heading_deg: f32) -> Self {
        Self {
            heading_deg,
            triangles: Vec::new(),
        }
    }

    /// Slide the grid by `offset` under a set that stays within 20 m of its origin.
    fn on_grid_offset(mut self, offset: [f32; 2]) -> Self {
        let [x, z] = offset.map(|offset| offset - 24.0);
        self.triangles
            .extend(super::tests::floor_quad(x, z, x + 0.5, z + 0.5, 0.0));
        self
    }

    pub(super) fn place(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let (sin, cos) = self.heading_deg.to_radians().sin_cos();
        [x * cos - z * sin, y, x * sin + z * cos]
    }

    /// `place` undone, for a point seen from above.
    fn local(&self, [x, z]: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.heading_deg.to_radians().sin_cos();
        [x * cos + z * sin, z * cos - x * sin]
    }

    fn triangle(mut self, corners: [[f32; 3]; 3]) -> Self {
        self.triangles
            .push(corners.map(|corner| self.place(corner)));
        self
    }

    /// A face over `x` by `z` that runs from height `y[0]` at `x[0]` to `y[1]`.
    fn face(self, x: [f32; 2], z: [f32; 2], y: [f32; 2]) -> Self {
        let [near, far] = [0, 1].map(|end| z.map(|z| [x[end], y[end], z]));
        self.triangle([near[0], far[1], far[0]])
            .triangle([near[0], near[1], far[1]])
    }

    fn floor(self, x: [f32; 2], z: [f32; 2], y: f32) -> Self {
        self.face(x, z, [y, y])
    }

    fn bake(&self, params: &NavParams) -> NavMeshSection {
        self.bake_among(params, &[])
    }

    pub(super) fn bake_among(
        &self,
        params: &NavParams,
        volumes: &[BlockingVolumeRecord],
    ) -> NavMeshSection {
        let geo = geo_from_triangles(&self.triangles);
        bake_navmesh_with_movers(&geo, params, &[], &[], volumes).expect("the set must bake")
    }

    /// The region under the local point `at`, on the level nearest `y`.
    fn region_at(&self, mesh: &NavMeshSection, at: [f32; 2], y: f32) -> usize {
        let [x, _, z] = self.place([at[0], 0.0, at[1]]);
        let cell = |at: f32, origin: f32| ((at - origin) / mesh.cell_size).floor() as u32;
        let (x, z) = (cell(x, mesh.origin[0]), cell(z, mesh.origin[2]));
        let off = |region: &NavRegion| (region_ref_height(region) - y).abs();
        mesh.regions
            .iter()
            .enumerate()
            .filter(|(_, r)| (r.x0..r.x1).contains(&x) && (r.z0..r.z1).contains(&z))
            .filter(|(_, r)| off(r) < STEP)
            .min_by(|a, b| off(a.1).total_cmp(&off(b.1)))
            .unwrap_or_else(|| panic!("no region at {at:?}, height {y}"))
            .0
    }
}

/// Whether portals lead from one region to another, through any others.
fn routes(mesh: &NavMeshSection, from: usize, to: usize) -> bool {
    let mut reached = vec![false; mesh.regions.len()];
    reached[from] = true;
    let mut pending = vec![from];
    while let Some(region) = pending.pop() {
        for portal in &mesh.portals {
            let (a, b) = (portal.region_a as usize, portal.region_b as usize);
            for (here, there) in [(a, b), (b, a)] {
                if here == region && !reached[there] {
                    reached[there] = true;
                    pending.push(there);
                }
            }
        }
    }
    reached[to]
}

pub(super) const RAMP_RISE: f32 = 6.0;
pub(super) const HALF_WIDTH: f32 = 4.0;

pub(super) fn run_of(angle_deg: f32) -> f32 {
    RAMP_RISE / angle_deg.to_radians().tan()
}

/// A floor, a ramp from its edge at the origin, and a landing `ledge` above the
/// ramp's head.
pub(super) fn ramp(angle_deg: f32, heading_deg: f32, ledge: f32) -> Set {
    let run = run_of(angle_deg);
    let width = [-HALF_WIDTH, HALF_WIDTH];
    let landing = RAMP_RISE + ledge;
    Set::turned(heading_deg)
        .floor([-6.0, 0.0], width, 0.0)
        .face([0.0, run], width, [0.0, RAMP_RISE])
        .floor([run, run + 6.0], width, landing)
}

pub(super) fn foot_reaches_top(
    set: &Set,
    mesh: &NavMeshSection,
    angle_deg: f32,
    top_y: f32,
) -> bool {
    let foot = set.region_at(mesh, [-3.0, 0.0], 0.0);
    let top = set.region_at(mesh, [run_of(angle_deg) + 3.0, 0.0], top_y);
    routes(mesh, foot, top)
}

#[test]
fn ramps_to_the_ceiling_join_foot_to_top_at_any_cell_size_and_heading() {
    for cell in CELLS {
        for angle in [30.0, 50.0, 60.0, 69.0] {
            for heading in HEADINGS {
                let set = ramp(angle, heading, 0.0);
                let mesh = set.bake(&params(cell));
                assert!(
                    foot_reaches_top(&set, &mesh, angle, RAMP_RISE),
                    "{angle} degree ramp, {cell} m cells, turned {heading}"
                );
            }
        }
    }
}

// Regression: near its foot a ramp is too low to stand under, and those columns
// took the floor beneath as theirs. Where the ramp then stood more than a step
// over the last of them, its foot was cut off.
#[test]
fn a_ramp_over_open_floor_joins_wherever_the_grid_falls() {
    let width = [-HALF_WIDTH, HALF_WIDTH];
    for cell in [0.25, 0.5] {
        for angle in [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 69.0] {
            for heading in HEADINGS {
                for offset in [[0.0, 0.0], [0.07, 0.19], [0.16, 0.04], [0.31, 0.43]] {
                    let run = 3.0 / f32::to_radians(angle).tan();
                    let set = Set::turned(heading)
                        .on_grid_offset(offset)
                        .floor([-3.0, run + 3.0], [-6.0, 6.0], 0.0)
                        .face([0.0, run], width, [0.0, 3.0])
                        .floor([run, run + 3.0], width, 3.0);
                    let mesh = set.bake(&NavParams {
                        agent_radius: 0.35,
                        step_height: 0.4,
                        ..params(cell)
                    });
                    let foot = set.region_at(&mesh, [-1.5, 0.0], 0.0);
                    let top = set.region_at(&mesh, [run + 1.5, 0.0], 3.0);
                    assert!(
                        routes(&mesh, foot, top),
                        "{angle} degree ramp, {cell} m cells, turned {heading}, grid {offset:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn ramp_past_the_ceiling_joins_nothing() {
    for cell in CELLS {
        for heading in HEADINGS {
            let set = ramp(71.0, heading, 0.0);
            let mesh = set.bake(&params(cell));
            assert!(
                !foot_reaches_top(&set, &mesh, 71.0, RAMP_RISE),
                "{cell} m cells, turned {heading}"
            );
        }
    }
}

#[test]
fn ramp_at_exactly_the_ceiling_is_walkable_on_every_heading() {
    for heading in (0..360).step_by(7).map(|turn| turn as f32) {
        let set = ramp(70.0, heading, 0.0);
        let mesh = set.bake(&params(0.25));
        assert!(
            foot_reaches_top(&set, &mesh, 70.0, RAMP_RISE),
            "turned {heading}"
        );
    }
}

#[test]
fn authored_ceiling_wins_over_the_default() {
    let bake = |angle, max_slope_deg| {
        let set = ramp(angle, 27.0, 0.0);
        let mesh = set.bake(&NavParams {
            max_slope_deg,
            ..params(0.25)
        });
        assert_eq!(mesh.max_slope_deg, max_slope_deg);
        foot_reaches_top(&set, &mesh, angle, RAMP_RISE)
    };
    assert_eq!(NavParams::default().max_slope_deg, 70.0);
    assert!(!bake(50.0, 45.0), "a lower ceiling cuts a ramp");
    assert!(bake(50.0, 50.0));
    assert!(bake(75.0, 80.0), "a higher ceiling opens one");
}

#[test]
fn ledge_taller_than_a_step_stays_cut() {
    for cell in CELLS {
        for heading in HEADINGS {
            let set = Set::turned(heading)
                .floor([-6.0, 0.0], [-4.0, 4.0], 0.0)
                .floor([0.0, 6.0], [-4.0, 4.0], LEDGE);
            let mesh = set.bake(&params(cell));
            let low = set.region_at(&mesh, [-3.0, 0.0], 0.0);
            let high = set.region_at(&mesh, [3.0, 0.0], LEDGE);
            assert!(
                !routes(&mesh, low, high),
                "{cell} m cells, turned {heading}"
            );
        }
    }
}

#[test]
fn ledge_at_a_ramps_head_joins_only_up_to_a_step() {
    for cell in CELLS {
        for angle in [30.0, 50.0, 60.0, 69.0] {
            for heading in HEADINGS {
                for (ledge, joins) in [(LEDGE, false), (-LEDGE, false), (0.45, true)] {
                    let set = ramp(angle, heading, ledge);
                    let mesh = set.bake(&params(cell));
                    assert_eq!(
                        foot_reaches_top(&set, &mesh, angle, RAMP_RISE + ledge),
                        joins,
                        "{ledge} m ledge on a {angle} degree ramp, {cell} m cells, turned {heading}"
                    );
                }
            }
        }
    }
}

#[test]
fn drop_beside_a_ramp_stays_cut_along_its_whole_side() {
    const SIDE: f32 = HALF_WIDTH;
    for cell in CELLS {
        for angle in [30.0, 60.0, 69.0] {
            for heading in HEADINGS {
                // The low ground runs along one side of the floor, the ramp and
                // the landing, a ledge below the floor.
                let run = run_of(angle);
                let set =
                    ramp(angle, heading, 0.0).floor([-6.0, run + 6.0], [SIDE, SIDE + 6.0], -LEDGE);
                let mesh = set.bake(&params(cell));
                let low = set.region_at(&mesh, [run * 0.5, SIDE + 3.0], -LEDGE);
                let foot = set.region_at(&mesh, [-3.0, 0.0], 0.0);
                assert!(
                    !routes(&mesh, low, foot),
                    "{angle} degree ramp, {cell} m cells, turned {heading}"
                );
                assert!(foot_reaches_top(&set, &mesh, angle, RAMP_RISE));
            }
        }
    }
}

#[test]
fn stair_flight_still_joins_and_stays_level() {
    for heading in HEADINGS {
        let mut set = Set::turned(heading).floor([-4.0, 0.0], [-2.0, 2.0], 0.0);
        for tread in 0..12 {
            let x = tread as f32 * 0.4;
            set = set.floor([x, x + 0.4], [-2.0, 2.0], (tread + 1) as f32 * 0.4);
        }
        let set = set.floor([4.8, 8.8], [-2.0, 2.0], 4.8);
        let mesh = set.bake(&params(0.25));
        let foot = set.region_at(&mesh, [-2.0, 0.0], 0.0);
        let top = set.region_at(&mesh, [6.8, 0.0], 4.8);
        assert!(routes(&mesh, foot, top), "turned {heading}");
        assert!(mesh.regions.iter().all(|region| region.slope_deg == 0.0));
    }
}

/// Assert each cell centred on the floor or the landing of a 60 degree ramp is
/// in a level region, one on the ramp's edge included, and each on the ramp in
/// one that records 60. Returns how many centres lay on an edge.
fn assert_level_ground_bakes_level(set: &Set, mesh: &NavMeshSection, what: &str) -> usize {
    const ON_EDGE_M: f32 = 1.0e-5;
    // The sampler reaches this far past a face's edge, so here either reads.
    const NEAR_EDGE_M: f32 = 2.0e-3;
    let run = run_of(60.0);
    let mut on_edge = 0;
    for region in &mesh.regions {
        for z in region.z0..region.z1 {
            for x in region.x0..region.x1 {
                let center = [
                    mesh.origin[0] + (x as f32 + 0.5) * mesh.cell_size,
                    mesh.origin[2] + (z as f32 + 0.5) * mesh.cell_size,
                ];
                let [along, across] = set.local(center);
                if across.abs() > HALF_WIDTH {
                    continue; // the floor that places the grid
                }
                if along <= ON_EDGE_M || along >= run - ON_EDGE_M {
                    on_edge += usize::from(along.abs().min((along - run).abs()) <= ON_EDGE_M);
                    assert_eq!(region.slope_deg, 0.0, "{what}: level cell {along} m along");
                } else if along > NEAR_EDGE_M && along < run - NEAR_EDGE_M {
                    assert!(
                        (region.slope_deg - 60.0).abs() < 0.01,
                        "{what}: ramp cell {along} m along records {}",
                        region.slope_deg
                    );
                }
            }
        }
    }
    on_edge
}

#[test]
fn floor_and_landing_of_a_steep_ramp_bake_level_wherever_the_grid_falls() {
    for cell in CELLS {
        for heading in (0..360).step_by(15).map(|turn| turn as f32) {
            for offset in [[0.0, 0.0], [0.03, 0.11], [0.125, 0.125], [0.2, 0.07]] {
                let set = ramp(60.0, heading, 0.0).on_grid_offset(offset);
                let mesh = set.bake(&params(cell));
                let what = format!("{cell} m cells, turned {heading}, grid at {offset:?}");
                assert_level_ground_bakes_level(&set, &mesh, &what);
            }
        }
    }
}

#[test]
fn ramp_edge_through_cell_centers_leaves_the_floor_level() {
    for heading in [0.0, 90.0, 180.0, 270.0] {
        for cell in CELLS {
            // Centres then fall on both of the ramp's lines through the origin.
            let set = ramp(60.0, heading, 0.0).on_grid_offset([cell * 0.5; 2]);
            let mesh = set.bake(&params(cell));
            let what = format!("{cell} m cells, turned {heading}");
            let on_edge = assert_level_ground_bakes_level(&set, &mesh, &what);
            assert!(on_edge > 0, "{what}: no centre fell on the ramp's edge");
        }
    }
}

#[test]
fn ramp_cell_as_low_as_the_floor_does_not_mark_the_floor_steep() {
    // Centres stand 0.4 mm up the ramp: past the floor's edge, yet within the
    // height band one region absorbs.
    let set = Set::turned(0.0)
        .floor([-2.0, 0.0], [-2.0, 2.0], 0.0)
        .face([0.0, run_of(60.0)], [-2.0, 2.0], [0.0, RAMP_RISE])
        .on_grid_offset([0.1254, 0.125]);
    let mesh = set.bake(&params(0.25));
    let at = |x: f32| mesh.regions[set.region_at(&mesh, [x, 0.0], 0.0)];
    let (floor, foot) = (at(-1.0), at(0.0));
    assert!(
        foot.floor_y_max < LEVEL_EPS,
        "the foot cell is near level height"
    );
    assert_eq!(floor.slope_deg, 0.0);
    assert!((foot.slope_deg - 60.0).abs() < 0.01);
}

/// A 60 degree face across the way, `rise` tall, up to a landing. `cut` builds
/// the face from its run and height.
fn bevel(heading_deg: f32, rise: f32, cut: impl Fn(Set, f32, f32) -> Set) -> Set {
    let run = rise / 60.0_f32.to_radians().tan();
    let set = Set::turned(heading_deg).floor([-3.0, 0.0], [-2.0, 2.0], 0.0);
    cut(set, run, rise).floor([run, run + 3.0], [-2.0, 2.0], rise)
}

/// One quad.
fn whole(set: Set, run: f32, rise: f32) -> Set {
    set.face([0.0, run], [-2.0, 2.0], [0.0, rise])
}

/// Three courses, each shorter than a step, whose vertical cuts never line up, so
/// they touch only at T-junctions.
fn in_courses(mut set: Set, run: f32, rise: f32) -> Set {
    let cuts: [&[f32]; 3] = [
        &[-2.0, -0.7, 2.0],
        &[-2.0, 0.4, 2.0],
        &[-2.0, -1.3, 1.1, 2.0],
    ];
    for (course, cuts) in cuts.into_iter().enumerate() {
        let at = [course as f32 / 3.0, (course + 1) as f32 / 3.0];
        for pair in cuts.array_windows::<2>() {
            set = set.face(at.map(|t| t * run), *pair, at.map(|t| t * rise));
        }
    }
    set
}

/// Two triangles that meet along a diagonal, the lower one split again.
fn in_triangles(set: Set, run: f32, rise: f32) -> Set {
    let (foot_left, foot_right) = ([0.0, 0.0, -2.0], [0.0, 0.0, 2.0]);
    let (head_left, head_right) = ([run, rise, -2.0], [run, rise, 2.0]);
    let middle = [run * 0.5, rise * 0.5, 0.0];
    set.triangle([foot_left, head_right, head_left])
        .triangle([foot_left, foot_right, middle])
        .triangle([middle, foot_right, head_right])
}

#[test]
fn face_height_decides_whether_its_slope_counts_however_it_is_cut() {
    type Cut = fn(Set, f32, f32) -> Set;
    let cuts: [(&str, Cut); 3] = [
        ("whole", whole),
        ("courses", in_courses),
        ("triangles", in_triangles),
    ];
    for (name, cut) in cuts {
        for heading in HEADINGS {
            // Fine cells, so centres fall on every piece.
            let steepest = |rise: f32| {
                let set = bevel(heading, rise, cut);
                let mesh = set.bake(&params(0.05));
                let foot = set.region_at(&mesh, [-1.5, 0.3], 0.0);
                let top = set.region_at(&mesh, [rise + 1.5, 0.3], rise);
                assert!(
                    routes(&mesh, foot, top),
                    "{name}, {rise} m, turned {heading}"
                );
                let slopes: Vec<f32> = mesh.regions.iter().map(|r| r.slope_deg).collect();
                let steep = slopes.iter().filter(|slope| **slope > 0.0);
                assert!(
                    steep.clone().all(|slope| (slope - 60.0).abs() < 0.05),
                    "{name}, {rise} m, turned {heading}: {slopes:?}"
                );
                steep.count()
            };
            for rise in [0.15, 0.4, STEP] {
                assert_eq!(
                    steepest(rise),
                    0,
                    "{name}, {rise} m bevel, turned {heading}"
                );
            }
            assert!(steepest(0.52) > 0, "{name}, turned {heading}");
        }
    }
}

#[test]
fn coplanar_faces_that_do_not_touch_are_measured_apart() {
    // Two 0.4 m bevels in one plane, a gap between them: together they span more
    // than a step, but no agent climbs both as one face.
    let run = 0.4 / 60.0_f32.to_radians().tan();
    let set = Set::turned(27.0)
        .face([0.0, run], [-2.0, -0.5], [0.0, 0.4])
        .face([run, run * 2.0], [0.5, 2.0], [0.4, 0.8]);
    let mesh = set.bake(&params(0.05));
    assert!(mesh.regions.iter().all(|region| region.slope_deg == 0.0));
}

#[test]
fn straight_ramp_bakes_one_region_per_row_of_cells() {
    let set = ramp(30.0, 0.0, 0.0);
    let mesh = set.bake(&params(0.25));
    let rows = (run_of(30.0) / 0.25).ceil() as usize;
    let sloped = mesh.regions.iter().filter(|r| r.slope_deg > 0.0).count();
    let level = mesh.regions.len() - sloped;
    assert!(sloped <= rows, "{sloped} sloped regions over {rows} rows");
    assert_eq!(level, 2, "the floor and the landing are one region each");
}

#[test]
fn ramps_bake_byte_identically_twice() {
    let set = in_courses(Set::turned(27.0), run_of(60.0), RAMP_RISE);
    let bytes = || set.bake(&params(0.25)).to_bytes();
    assert_eq!(bytes(), bytes());
}
