// The sorted stage without a GPU: which faces become panes, which of them a
// frame sorts, the runs it draws in, and what the glass shader and pipeline
// ask of a device.
// See: context/lib/rendering_pipeline.md §7.3a, §10

use postretro_level_format::surface_class::{SeeThroughRules, TextureSurface};
use postretro_render_data::geometry::{BvhLeaf, WorldVertex};

use super::pipeline::{GLASS_BLEND, glass_shader_source};
use super::*;
use crate::render::cutout_depth::tests::stage_counts;
use crate::render::kinematic_ghost::tests::{validate, wgsl_fn};
use crate::render::{SHADER_SOURCE, forward_bind_group_layout_entries};

const SURFACES: [TextureSurface; 3] = [
    TextureSurface::Opaque,
    TextureSurface::Cutout(SeeThroughRules::CUTOUT_DEFAULT),
    TextureSurface::Translucent(SeeThroughRules::TRANSLUCENT_DEFAULT),
];
const OPAQUE: u32 = 0;
const CUTOUT: u32 = 1;
const GLASS: u32 = 2;

/// Upright metre squares, one leaf each: bucket, cell, the z it stands at.
/// Every one faces −Z; a `two_sided` one also holds the winding facing +Z.
struct Level {
    vertices: Vec<WorldVertex>,
    indices: Vec<u32>,
    leaves: Vec<BvhLeaf>,
}

fn level(squares: &[(u32, u32, f32)], two_sided: bool) -> Level {
    let mut level = Level {
        vertices: Vec::new(),
        indices: Vec::new(),
        leaves: Vec::new(),
    };
    for &(bucket, cell, z) in squares {
        let base = level.vertices.len() as u32;
        let corners = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
        level.vertices.extend(corners.map(|[x, y]| WorldVertex {
            position: [x, y, z],
            base_uv: [0.0; 2],
            normal_oct: [0; 2],
            tangent_packed: [0; 2],
            lightmap_uv: [0; 2],
            lightmap_block: 0,
            animated_block: 0,
        }));
        let first = level.indices.len() as u32;
        let windings: &[u32] = if two_sided {
            &[0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2]
        } else {
            &[0, 1, 2, 0, 2, 3]
        };
        level.indices.extend(windings.iter().map(|i| base + i));
        level.leaves.push(BvhLeaf {
            aabb_min: [0.0, 0.0, z],
            aabb_max: [1.0, 1.0, z],
            material_bucket_id: bucket,
            index_offset: first,
            index_count: windings.len() as u32,
            cell_id: cell,
            chunk_range_start: 0,
            chunk_range_count: 0,
        });
    }
    level
}

fn panes(level: &Level) -> LevelPanes {
    LevelPanes::collect(&SURFACES, &level.leaves, &level.vertices, &level.indices)
}

/// Before every square, looking at them.
const EYE: Vec3 = Vec3::new(0.5, 0.5, 0.0);

fn ahead(eye: Vec3) -> Mat4 {
    glam::camera::rh::proj::directx::perspective(1.2, 1.0, 0.1, 100.0)
        * glam::camera::rh::view::look_at_mat4(eye, eye + Vec3::Z, Vec3::Y)
}

#[test]
fn level_panes_hold_each_translucent_face_alone() {
    let level = level(
        &[
            (OPAQUE, 0, 2.0),
            (CUTOUT, 0, 3.0),
            (GLASS, 0, 4.0),
            (GLASS, 1, 5.0),
        ],
        false,
    );
    let panes = panes(&level);
    assert_eq!(panes.len(), 2);
    assert_eq!([panes.indices(0), panes.indices(1)], [12..18, 18..24]);

    let opaque = LevelPanes::collect(&[], &level.leaves, &level.vertices, &level.indices);
    assert_eq!(
        opaque.len(),
        0,
        "a level with no class record holds no glass"
    );
}

// A leaf wound both ways holds a face to each side: an eye sorts and draws the
// one turned its way.
#[test]
fn a_leaf_wound_both_ways_gives_one_pane_a_side() {
    let level = level(&[(GLASS, 0, 4.0)], true);
    let panes = panes(&level);
    assert_eq!(panes.len(), 2);
    assert_eq!([panes.indices(0), panes.indices(1)], [0..6, 6..12]);
    let facing = |eye| {
        panes
            .facing(&VisibleCells::DrawAll, eye)
            .map(|(index, _)| index)
            .collect::<Vec<_>>()
    };
    assert_eq!(facing(EYE), [0]);
    assert_eq!(facing(Vec3::new(0.5, 0.5, 9.0)), [1]);
}

// The camera cull's answer stays on the GPU, so a pane asks the frame's
// visible cells itself.
#[test]
fn panes_of_hidden_cells_and_turned_faces_stay_out_of_the_sort() {
    let level = level(&[(GLASS, 2, 3.0), (GLASS, 5, 4.0), (GLASS, 7, 5.0)], false);
    let panes = panes(&level);
    let facing = |visible: &VisibleCells, eye| {
        panes
            .facing(visible, eye)
            .map(|(index, _)| index)
            .collect::<Vec<_>>()
    };
    assert_eq!(facing(&VisibleCells::DrawAll, EYE), [0, 1, 2]);
    assert_eq!(facing(&VisibleCells::Culled(vec![2, 7]), EYE), [0, 2]);
    assert!(facing(&VisibleCells::Culled(vec![3, 6]), EYE).is_empty());
    assert!(facing(&VisibleCells::Culled(Vec::new()), EYE).is_empty());
    assert!(facing(&VisibleCells::DrawAll, Vec3::new(0.5, 0.5, 9.0)).is_empty());
}

#[test]
fn a_stage_of_panes_draws_far_to_near_and_opens_no_pass_when_none_is_in_view() {
    let level = level(&[(GLASS, 0, 3.0), (GLASS, 0, 5.0), (GLASS, 0, 4.0)], false);
    let panes = panes(&level);
    let mut stage = SortedStage::default();
    assert!(!stage.has_draws());

    let mut sort = |eye: Vec3, view_proj| {
        stage.sort(
            None,
            &panes,
            std::iter::empty(),
            &VisibleCells::DrawAll,
            view_proj,
            eye,
        );
        assert!(!stage.draws_fluid());
        assert_eq!(stage.has_draws(), stage.runs().next().is_some());
        stage
            .runs()
            .flat_map(|run| match run {
                StageRun::Panes { ids, first } => {
                    ids.iter().map(|id| id - first).collect::<Vec<_>>()
                }
                other => panic!("only panes here: {other:?}"),
            })
            .collect::<Vec<u32>>()
    };
    assert_eq!(sort(EYE, ahead(EYE)), [1, 2, 0]);
    let aside = EYE + Vec3::X * 50.0;
    assert!(sort(aside, ahead(aside)).is_empty());
}

// A run holds neighbours of one kind, a pane's id counts past the level's
// planes and a mover's pane's past the level's panes.
#[test]
fn stage_runs_split_where_fluid_and_glass_take_turns() {
    let mut order = SortedStageOrder::default();
    let level = level(
        &[
            (GLASS, 0, 8.0),
            (GLASS, 0, 7.0),
            (GLASS, 0, 6.0),
            (GLASS, 0, 5.0),
            (GLASS, 0, 4.0),
            (GLASS, 0, 3.0),
        ],
        false,
    );
    let panes = panes(&level);
    order.begin(StageView::new(ahead(EYE), EYE));
    // Farthest to nearest: plane 1, panes 0 and 1, movers' panes 0 and 1,
    // plane 0. Two kinds of glass abut, and still split.
    for (id, (_, outline)) in [1, 2, 3, 4, 5, 0]
        .into_iter()
        .zip(panes.facing(&VisibleCells::DrawAll, EYE))
    {
        order.push(id, outline.as_unit());
    }
    order.resolve();
    let mut stage = SortedStage {
        order,
        plane_count: 2,
        first_mover_pane: 4,
        draws_fluid: true,
        ..Default::default()
    };
    assert_eq!(
        stage.runs().collect::<Vec<_>>(),
        [
            StageRun::Fluid(&[1]),
            StageRun::Panes {
                ids: &[2, 3],
                first: 2
            },
            StageRun::MoverPanes {
                ids: &[4, 5],
                first: 4
            },
            StageRun::Fluid(&[0]),
        ]
    );

    stage.clear();
    assert!(!stage.has_draws() && !stage.draws_fluid());
    assert_eq!(stage.runs().count(), 0);
}

/// A metre square at the origin facing −Z, its middle at the origin.
fn door_outline() -> UnitOutline {
    let corners =
        [[-0.5, -0.5], [-0.5, 0.5], [0.5, 0.5], [0.5, -0.5]].map(|[x, y]| Vec3::new(x, y, 0.0));
    let triangles = [[0, 1, 2], [0, 2, 3]].map(|triangle| triangle.map(|i: usize| corners[i]));
    UnitOutline::from_triangles(&triangles).expect("a square has an area")
}

// Pins S28 and S31: a door sorts where its pose puts it, not where it was
// compiled, so one level's panes sort either side of it as it moves.
#[test]
fn a_movers_pane_sorts_where_its_pose_puts_it() {
    let level = level(&[(GLASS, 0, 4.0)], false);
    let panes = panes(&level);
    let door = door_outline();
    let mut stage = SortedStage::default();
    let mut sort = |pose: Mat4| {
        stage.sort(
            None,
            &panes,
            std::iter::once((0, &door, pose)),
            &VisibleCells::DrawAll,
            ahead(EYE),
            EYE,
        );
        stage
            .runs()
            .map(|run| match run {
                StageRun::Panes { ids, first } => (false, ids[0] - first, ids.len()),
                StageRun::MoverPanes { ids, first } => (true, ids[0] - first, ids.len()),
                StageRun::Fluid(planes) => panic!("no fluid here: {planes:?}"),
            })
            .collect::<Vec<_>>()
    };
    let at = |z: f32| Mat4::from_translation(Vec3::new(0.5, 0.5, z));
    let (pane, mover) = ((false, 0, 1), (true, 0, 1));
    assert_eq!(sort(at(6.0)), [mover, pane]);
    assert_eq!(sort(at(3.0)), [pane, mover]);
    // Turned round it shows its back; slid behind the eye it is out of view.
    let turned = at(3.0) * Mat4::from_rotation_y(std::f32::consts::PI);
    assert_eq!(sort(turned), [pane]);
    assert_eq!(sort(at(-3.0)), [pane]);
}

// A door turned a quarter way keeps a tight box and its own plane: its box at
// rest, turned as a box, would be wider.
#[test]
fn a_posed_unit_carries_every_corner_and_keeps_tight_bounds() {
    let door = door_outline();
    let pose = Mat4::from_translation(Vec3::new(3.0, 1.0, 7.0))
        * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_4);
    let (mut hull, mut corners) = (Vec::new(), Vec::new());
    let unit = posed_unit(&door, pose, &mut hull, &mut corners);
    let rest = door.as_unit();
    assert_eq!(unit.hull.len(), rest.hull.len());
    assert_eq!(unit.piece_ends, rest.piece_ends);
    for (posed, corner) in unit.corners.iter().zip(rest.corners) {
        assert!(posed.distance(pose.transform_point3(*corner)) < 1.0e-5);
        assert!((*posed - unit.point).dot(unit.normal).abs() < 1.0e-5);
    }
    assert!((unit.normal.length() - 1.0).abs() < 1.0e-5);
    assert!(unit.normal.dot(pose.transform_vector3(Vec3::NEG_Z)) > 0.999);
    let half = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    let (min, max) = (Vec3::new(-half, -0.5, -half), Vec3::new(half, 0.5, half));
    let middle = Vec3::new(3.0, 1.0, 7.0);
    assert!(unit.bounds_min.distance(middle + min) < 1.0e-5);
    assert!(unit.bounds_max.distance(middle + max) < 1.0e-5);
}

/// `source` without its comments and whitespace.
fn squashed(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

// Glass is lit as a wall is, by the same terms: outside its few edits its
// shader is forward's, and it keeps every texel, however clear.
#[test]
fn glass_shades_as_forward_does_apart_from_its_shadow_and_its_blend() {
    for cube in [true, false] {
        let glass = glass_shader_source(cube);
        validate(&glass);
        let shade = squashed(wgsl_fn(&glass, "forward_shade"));
        for kept in [
            "letsdf_force_lit=true;",
            "sdf_factor=vec4<f32>(1.0);",
            "letrgb=base_color.rgb*total_light*base_color.a+emissive+highlight;",
        ] {
            assert_eq!(shade.matches(kept).count(), 1, "{kept}");
        }
        assert!(!shade.contains("upsample_shadow_factor("));
        assert!(!squashed(&glass).contains("discard"));
    }
    let glass = glass_shader_source(true);
    let changed: Vec<_> = SHADER_SOURCE
        .lines()
        .zip(glass.lines())
        .filter(|(forward, glass)| forward != glass)
        .collect();
    assert_eq!(changed.len(), 5, "{changed:?}");
    assert_eq!(SHADER_SOURCE.lines().count(), glass.lines().count());
}

// Premultiplied over: a clear texel's highlight and glow add whole, and the
// scene's alpha stays what an opaque surface left, 1.
#[test]
fn glass_blends_premultiplied_and_keeps_an_opaque_target_opaque() {
    for component in [GLASS_BLEND.color, GLASS_BLEND.alpha] {
        assert_eq!(component.src_factor, wgpu::BlendFactor::One);
        assert_eq!(component.dst_factor, wgpu::BlendFactor::OneMinusSrcAlpha);
        assert_eq!(component.operation, wgpu::BlendOperation::Add);
    }
}

// The pipeline takes forward's groups as they are. Forward sits at the
// sampled-texture ceiling, so a texture glass alone read would break it on
// the smallest device.
#[test]
fn glass_pipeline_bindings_stay_within_device_limits() {
    for cube in [true, false] {
        let groups = forward_bind_group_layout_entries(cube);
        let entries: Vec<_> = groups.iter().flatten().copied().collect();
        let fragment = stage_counts(&entries, wgpu::ShaderStages::FRAGMENT);
        let vertex = stage_counts(&entries, wgpu::ShaderStages::VERTEX);
        // Material 4 textures, SH 3, lightmap 5, spot shadow 4, or 3 without
        // the cube array. Storage: lighting 5, SH 3.
        assert_eq!(fragment, [if cube { 16 } else { 15 }, 5, 7, 8]);
        // SH 5 textures. Storage: lighting 5, the lightmap block table, and the
        // 2 animated-light buffers sprites read through the shared SH layout:
        // the downlevel limit of 8.
        assert_eq!(vertex, [5, 1, 3, 8]);

        // Every binding the shader declares is in the layout it is built with.
        let module = validate(&glass_shader_source(cube));
        for (_, variable) in module.global_variables.iter() {
            let Some(binding) = &variable.binding else {
                continue;
            };
            assert!(
                groups[binding.group as usize]
                    .iter()
                    .any(|entry| entry.binding == binding.binding),
                "{:?} at {binding:?}",
                variable.name
            );
        }
    }
}
