// CPU-side skinned-mesh visibility and clip metadata.
// See: context/lib/rendering_pipeline.md §9

use postretro_level_loader::{CellLocatorChild, LevelWorld};
pub use postretro_model::ClipMetadata;
use postretro_render_data::cone_frustum::Aabb;
use postretro_visibility::VisibleCells;

/// How far a model's cell-cull point sits above its origin, along the model's
/// own up axis, in metres.
///
/// Models are authored with the origin between the feet, so a placed model's
/// origin lies on the floor it stands on. The cell locator sends a point on a
/// splitting plane to the plane's front child, and a floor-height splitter is
/// often a wall brush's downward-facing bottom face, whose front is the solid
/// beneath the floor. The lift moves the point off that plane into the space
/// the body occupies. 5 cm clears f32 rounding of plane distances by orders of
/// magnitude and stays far below any body height. The lightmap walk
/// measurement probes a floor's standing cell at the same height
/// (`FLOOR_PROBE`); the two are separate constants.
pub const MESH_CULL_LIFT: f32 = 0.05;

/// How many far sides one box descent holds while it follows the near ones.
/// Only a plane the box straddles, with a subtree on both sides, takes a place,
/// so a body needs a handful.
const MAX_HELD_SIDES: usize = 64;

/// The lifted point a model is first located at for its cell cull: its origin
/// raised [`MESH_CULL_LIFT`] along its own up axis, taken from `model`, the
/// model's world transform. Following the model's up rather than world up
/// keeps a prop mounted on a wall or hung from a ceiling, turned so its feet
/// face the surface, lifted off that surface into the room. A degenerate axis
/// (zero or non-finite scale) lifts along world up.
fn mesh_cull_point(model: &glam::Mat4) -> glam::Vec3 {
    let up = model
        .transform_vector3(glam::Vec3::Y)
        .normalize_or(glam::Vec3::Y);
    model.w_axis.truncate() + up * MESH_CULL_LIFT
}

/// The cell a model stands in: the cell holding its [`mesh_cull_point`], or,
/// when that cell is solid or exterior, the cell holding its bare origin.
///
/// No view draws a solid or exterior cell, so a lift into one left the open
/// space: a prop pivoted at its top and hung upright from a ceiling lifts into
/// the ceiling, or through a roof thinner than the lift into the void. Its
/// origin then decides.
pub fn locate_mesh_cell(world: &LevelWorld, model: &glam::Mat4) -> u32 {
    let lifted = world.locate_cell(mesh_cull_point(model));
    let closed = |cell: &postretro_level_loader::CellData| cell.is_solid || cell.is_exterior;
    let cell = if world.cells.get(lifted).is_some_and(closed) {
        world.locate_cell(model.w_axis.truncate())
    } else {
        lifted
    };
    cell as u32
}

/// Pure cull decision for one skinned-mesh instance in each of `views` —
/// GPU-free, unit-testable. `model` is its world transform and `bounds` its
/// model's box in world space.
///
/// A view draws the instance iff it is `DrawAll`, or it sees a cell the
/// instance touches: the one it stands in ([`locate_mesh_cell`]), or any its
/// box reaches. So where its feet stand never hides the rest of it. The box may
/// reach a cell the body does not, and a visible cell is no proof of line of
/// sight; both cost a draw that depth hides. A visible set lists only cells
/// with faces, so a body wholly inside faceless ones is still culled.
///
/// Bounds that enclose nothing (a model not loaded) or are not finite leave the
/// standing cell to decide alone.
///
/// The real collector (`scripting/frame_systems/mesh_render.rs`) and the ghost
/// collector (`ghost_render.rs`) both cull here, before pushing an instance
/// into the draw list, so the renderer's GPU pass never needs a world
/// reference. Views asked together share one descent.
pub fn mesh_visible_in_views<const VIEWS: usize>(
    world: &LevelWorld,
    views: [&VisibleCells; VIEWS],
    model: &glam::Mat4,
    bounds: &Aabb,
) -> [bool; VIEWS] {
    // `DrawAll` short-circuits before any lookup: every instance draws, so a
    // locator descent is pure waste on that path.
    let mut drawn = views.map(|cells| matches!(cells, VisibleCells::DrawAll));
    if drawn == [true; VIEWS] {
        return drawn;
    }
    // Marks the views that see `cell`; true once every view draws.
    let mut settles = |cell: usize| {
        for (drawn, cells) in drawn.iter_mut().zip(views) {
            *drawn = *drawn || mesh_visible_in_cell(cells, cell as u32);
        }
        drawn == [true; VIEWS]
    };
    // Settles most drawn bodies in one plain descent.
    if settles(locate_mesh_cell(world, model) as usize) {
        return drawn;
    }
    if encloses_space(bounds) && !visit_touched_cells(world, bounds, &mut settles) {
        return [true; VIEWS];
    }
    drawn
}

/// Whether `bounds` is a box a body can fill: finite, not inverted, and more
/// than a point. A flat one counts: a decal-thin prop has one.
fn encloses_space(bounds: &Aabb) -> bool {
    bounds.min.is_finite()
        && bounds.max.is_finite()
        && bounds.min.cmple(bounds.max).all()
        && bounds.min != bounds.max
}

/// Hands `visit` every cell the locator puts some point of `bounds` in, until
/// it returns `true`. A cell may come twice, and one just past the box may come
/// too, where splitters meet at an angle.
///
/// Sides are taken as [`LevelWorld::locate_cell`] takes them: a point on a
/// plane belongs to the front.
///
/// Returns `false` when it gave up with more than [`MAX_HELD_SIDES`] sides
/// still to follow; the box may then touch any cell. The walk neither recurses
/// nor allocates, since a valid locator can be nearly a list: a bare cell is
/// visited before the subtree beside it, so such a tree holds one side at most.
fn visit_touched_cells(
    world: &LevelWorld,
    bounds: &Aabb,
    mut visit: impl FnMut(usize) -> bool,
) -> bool {
    // Halved before they meet, so a box as large as f32 holds stays finite.
    let (min, max) = (bounds.min * 0.5, bounds.max * 0.5);
    let centre = min + max;
    let half_extent = max - min;
    let mut held = [CellLocatorChild::Cell(0); MAX_HELD_SIDES];
    let mut held_count = 0;
    let mut current = world.cell_locator_root;

    loop {
        match current {
            CellLocatorChild::Cell(cell) => {
                if visit(cell) || held_count == 0 {
                    return true;
                }
                held_count -= 1;
                current = held[held_count];
            }
            CellLocatorChild::Node(index) => {
                let node = &world.cell_locator_nodes[index];
                let side = node.plane_normal.dot(centre) - node.plane_distance;
                let reach = node.plane_normal.abs().dot(half_extent);
                let (near, far, straddles) = if side >= 0.0 {
                    (node.front, node.back, side - reach < 0.0)
                } else {
                    (node.back, node.front, side + reach >= 0.0)
                };
                if !straddles {
                    current = near;
                    continue;
                }
                if held_count == MAX_HELD_SIDES {
                    return false;
                }
                let (first, later) = match far {
                    CellLocatorChild::Cell(_) => (far, near),
                    CellLocatorChild::Node(_) => (near, far),
                };
                held[held_count] = later;
                held_count += 1;
                current = first;
            }
        }
    }
}

/// Pure cull decision for a point-located instance (a billboard ghost): it
/// draws iff the visible set is `DrawAll`, or the cell `pos` lands in is a
/// member of the visible cell set. Skinned meshes cull by
/// [`mesh_visible_in_views`] instead. The locator lookup and the membership
/// decision are split so the decision is unit-testable without constructing a
/// full `LevelWorld`.
pub fn mesh_visible(world: &LevelWorld, visible: &VisibleCells, pos: glam::Vec3) -> bool {
    // `DrawAll` short-circuits before the cell lookup: every instance draws, so
    // the locator descent is pure waste on that path.
    let VisibleCells::Culled(_) = visible else {
        return true;
    };
    let cell = world.locate_cell(pos) as u32;
    mesh_visible_in_cell(visible, cell)
}

/// Membership half of the cull decision: does `cell_id` draw given `visible`?
/// `DrawAll` always draws; otherwise the cell must be in the visible cell set,
/// which is ascending, so membership is a binary search. Pure data logic — no
/// world, no GPU.
fn mesh_visible_in_cell(visible: &VisibleCells, cell_id: u32) -> bool {
    match visible {
        VisibleCells::DrawAll => true,
        VisibleCells::Culled(cells) => cells.binary_search(&cell_id).is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec3};
    use postretro_level_loader::{CellData, CellLocatorNodeData};
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn mesh_cull_excludes_instance_in_nonvisible_cell() {
        let visible = VisibleCells::Culled(vec![0]);
        assert!(!mesh_visible_in_cell(&visible, 1));
    }

    #[test]
    fn mesh_cull_point_lifts_the_origin_along_the_model_up_axis() {
        use glam::Quat;
        let origin = Vec3::new(3.0, 0.0, -2.0);
        let upright = Mat4::from_scale_rotation_translation(
            Vec3::splat(4.0),
            Quat::from_rotation_y(1.0),
            origin,
        );
        assert!(
            mesh_cull_point(&upright).abs_diff_eq(origin + Vec3::Y * MESH_CULL_LIFT, 1e-6),
            "an upright model lifts straight up, by the lift alone whatever its scale or yaw",
        );
        // Turned a quarter about +Z, the model's up is world -X: a prop with
        // its feet against a wall on its +X side.
        let on_wall = Mat4::from_rotation_translation(
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            origin,
        );
        assert!(
            mesh_cull_point(&on_wall).abs_diff_eq(origin - Vec3::X * MESH_CULL_LIFT, 1e-6),
            "a turned model lifts along its own up",
        );
        let collapsed = Mat4::from_scale_rotation_translation(Vec3::ZERO, Quat::IDENTITY, origin);
        assert!(
            mesh_cull_point(&collapsed).abs_diff_eq(origin + Vec3::Y * MESH_CULL_LIFT, 1e-6),
            "a zero-scale model, with no up axis, lifts along world up",
        );
    }

    #[test]
    fn mesh_cull_includes_instance_in_visible_cell() {
        let visible = VisibleCells::Culled(vec![0, 1]);
        assert!(mesh_visible_in_cell(&visible, 1));
    }

    #[test]
    fn mesh_cull_finds_every_member_of_a_wide_ascending_set() {
        let visible = VisibleCells::Culled((0..200).map(|cell| cell * 3).collect());
        for cell in 0..600 {
            assert_eq!(mesh_visible_in_cell(&visible, cell), cell % 3 == 0);
        }
    }

    #[test]
    fn mesh_cull_includes_instance_on_draw_all() {
        assert!(mesh_visible_in_cell(&VisibleCells::DrawAll, 1));
        assert!(mesh_visible_in_cell(&VisibleCells::DrawAll, 999));
    }

    /// Empty open cells `0..cells` behind the locator `nodes`, rooted at the
    /// first. Set directly: the validating constructor recurses, and a deep
    /// tree is one of the cases.
    fn located_world(cells: usize, nodes: Vec<CellLocatorNodeData>) -> LevelWorld {
        let cell = CellData {
            bounds_min: Vec3::splat(-1.0e3),
            bounds_max: Vec3::splat(1.0e3),
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        };
        let root = CellLocatorChild::Cell(0);
        let mut world =
            LevelWorld::new_visibility_only(vec![cell; cells], vec![], root, vec![], vec![], false)
                .unwrap();
        if !nodes.is_empty() {
            world.cell_locator_root = CellLocatorChild::Node(0);
        }
        world.cell_locator_nodes = nodes;
        world
    }

    fn split(
        plane_normal: Vec3,
        plane_distance: f32,
        front: CellLocatorChild,
        back: CellLocatorChild,
    ) -> CellLocatorNodeData {
        CellLocatorNodeData {
            plane_normal,
            plane_distance,
            front,
            back,
        }
    }

    /// Cell 0 at x >= 0, cell 1 behind it.
    fn split_at_x_zero() -> LevelWorld {
        let (front, back) = (CellLocatorChild::Cell(0), CellLocatorChild::Cell(1));
        located_world(2, vec![split(Vec3::X, 0.0, front, back)])
    }

    /// A box 0.7 m wide and 1.8 m tall, standing at `feet`.
    fn body_box(feet: Vec3) -> Aabb {
        Aabb {
            min: feet - Vec3::new(0.35, 0.0, 0.35),
            max: feet + Vec3::new(0.35, 1.8, 0.35),
        }
    }

    fn drawn_with(world: &LevelWorld, cells: &[u32], feet: Vec3, bounds: &Aabb) -> bool {
        let visible = VisibleCells::Culled(cells.to_vec());
        let [drawn] =
            mesh_visible_in_views(world, [&visible], &Mat4::from_translation(feet), bounds);
        drawn
    }

    #[test]
    fn mesh_draws_by_any_cell_its_box_reaches() {
        let world = split_at_x_zero();
        for (x, in_front, in_back) in [
            (2.0, true, false),
            (0.2, true, true),
            // On the plane, a box's side belongs to the front, as a point does.
            (0.35, true, false),
            (-0.35, true, true),
            (-0.2, true, true),
            (-0.5, false, true),
        ] {
            let feet = Vec3::new(x, 0.0, 0.0);
            let drawn = |cell| drawn_with(&world, &[cell], feet, &body_box(feet));
            assert_eq!((drawn(0), drawn(1)), (in_front, in_back), "x = {x}");
            assert!(!drawn(7), "x = {x}: no visible cell in reach");
        }
    }

    #[test]
    fn mesh_with_no_usable_box_draws_by_the_cell_it_stands_in() {
        let world = split_at_x_zero();
        let feet = Vec3::new(-0.2, 0.0, 0.0);
        let body = body_box(feet);
        let point = Aabb {
            min: feet,
            max: feet,
        };
        let nan = Aabb {
            max: body.max.with_y(f32::NAN),
            ..body
        };
        let unbounded = Aabb {
            max: Vec3::INFINITY,
            ..body
        };
        for bounds in [Aabb::default(), point, Aabb::empty(), nan, unbounded] {
            assert!(drawn_with(&world, &[1], feet, &bounds), "{bounds:?}");
            assert!(!drawn_with(&world, &[0], feet, &bounds), "{bounds:?}");
        }
        let flat = Aabb {
            max: body.max.with_y(body.min.y),
            ..body
        };
        assert!(
            drawn_with(&world, &[0], feet, &flat),
            "a flat box still reaches"
        );
        // A box that misses its own model, as a skinned one can, hides nothing.
        let elsewhere = body_box(Vec3::new(5.0, 0.0, 0.0));
        assert!(drawn_with(&world, &[1], feet, &elsewhere));
    }

    #[test]
    fn mesh_visibility_answers_each_view_by_its_own_cells() {
        let world = split_at_x_zero();
        let [front, back, neither] = [vec![0], vec![1], vec![]].map(VisibleCells::Culled);
        let views = [&front, &back, &neither, &VisibleCells::DrawAll];
        let drawn_at = |x: f32| {
            let feet = Vec3::new(x, 0.0, 0.0);
            mesh_visible_in_views(
                &world,
                views,
                &Mat4::from_translation(feet),
                &body_box(feet),
            )
        };
        assert_eq!(drawn_at(2.0), [true, false, false, true]);
        assert_eq!(drawn_at(-2.0), [false, true, false, true]);
        assert_eq!(drawn_at(-0.2), [true, true, false, true]);
    }

    #[test]
    fn mesh_cull_walks_a_locator_of_any_depth_without_guessing_hidden() {
        const HIDDEN: u32 = 9;
        let feet = Vec3::new(0.1, 0.0, 0.0);
        let bounds = body_box(feet);
        let last = |index: usize, count: usize, next: usize| {
            if index + 1 == count {
                CellLocatorChild::Cell(1)
            } else {
                CellLocatorChild::Node(next)
            }
        };

        // Nearly a list: every plane straddled, a bare cell on one side.
        const LONG: usize = 100_000;
        let list = (0..LONG)
            .map(|i| {
                split(
                    Vec3::X,
                    0.0,
                    CellLocatorChild::Cell(0),
                    last(i, LONG, i + 1),
                )
            })
            .collect();
        let world = located_world(2, list);
        assert!(drawn_with(&world, &[1], feet, &bounds), "its far end");
        assert!(!drawn_with(&world, &[HIDDEN], feet, &bounds), "no guess");

        // A subtree on both sides of every straddled plane, the longer one near.
        const DEEP: usize = MAX_HELD_SIDES + 2;
        let bushy = (0..DEEP)
            .flat_map(|i| {
                let side = CellLocatorChild::Node(2 * i + 1);
                let cell = CellLocatorChild::Cell(0);
                [
                    split(Vec3::X, 0.0, last(i, DEEP, 2 * i + 2), side),
                    split(Vec3::Y, 0.5, cell, cell),
                ]
            })
            .collect();
        let world = located_world(2, bushy);
        assert!(
            drawn_with(&world, &[HIDDEN], feet, &bounds),
            "past the held limit it draws rather than hide a body"
        );
    }

    /// A complete tree of splitters, each leaf its own cell.
    fn splitter_tree() -> impl Strategy<Value = LevelWorld> {
        const NODES: usize = 31;
        let plane = (
            prop::array::uniform3(-1.0f32..1.0),
            -3.0f32..3.0,
            prop::bool::ANY,
        );
        prop::collection::vec(plane, NODES).prop_map(|planes| {
            let child = |index: usize| match index.checked_sub(NODES) {
                Some(cell) => CellLocatorChild::Cell(cell),
                None => CellLocatorChild::Node(index),
            };
            let nodes = planes
                .into_iter()
                .enumerate()
                .map(|(i, (normal, distance, axial))| {
                    let normal = Vec3::from_array(normal);
                    let normal = if axial {
                        [Vec3::X, Vec3::NEG_Y, Vec3::Z][i % 3]
                    } else {
                        normal.normalize_or(Vec3::Y)
                    };
                    split(normal, distance, child(2 * i + 1), child(2 * i + 2))
                })
                .collect();
            located_world(NODES + 1, nodes)
        })
    }

    proptest! {
        /// No part of a body in a visible cell is ever culled.
        #[test]
        fn mesh_draws_when_any_point_of_its_box_is_in_a_visible_cell(
            world in splitter_tree(),
            min in prop::array::uniform3(-3.0f32..3.0),
            size in prop::array::uniform3(0.01f32..3.0),
            at in prop::array::uniform3(0.001f32..0.999),
        ) {
            let (min, size) = (Vec3::from_array(min), Vec3::from_array(size));
            let bounds = Aabb { min, max: min + size };
            let seen = world.locate_cell(min + size * Vec3::from_array(at)) as u32;
            prop_assert!(drawn_with(&world, &[seen], min, &bounds));
        }
    }
}
