// Fluid surface planes: one flat unit per plane, tiling each volume's draws.
// See: context/lib/testing_guide.md

use glam::Vec3;
use postretro_level_format::environment_volumes::{
    EnvironmentSurfaceFace, EnvironmentSurfaceVertex, EnvironmentVolumeRecord,
};

use crate::fluid_surface::{FluidSurfaceMesh, pack_fluid_surfaces};

fn face(texture_index: u32, corners: [[f32; 3]; 4]) -> EnvironmentSurfaceFace {
    EnvironmentSurfaceFace {
        texture_index,
        vertices: corners
            .into_iter()
            .map(|position| EnvironmentSurfaceVertex {
                position,
                uv: [0.0; 2],
            })
            .collect(),
    }
}

/// A one-metre top at `y`, facing up.
fn top(texture_index: u32, x: f32, y: f32) -> EnvironmentSurfaceFace {
    face(
        texture_index,
        [
            [x, y, 0.0],
            [x, y, 1.0],
            [x + 1.0, y, 1.0],
            [x + 1.0, y, 0.0],
        ],
    )
}

/// A one-metre side in the plane `z = 1`, facing +Z.
fn side(texture_index: u32, x: f32) -> EnvironmentSurfaceFace {
    face(
        texture_index,
        [
            [x, 0.0, 1.0],
            [x + 1.0, 0.0, 1.0],
            [x + 1.0, 1.0, 1.0],
            [x, 1.0, 1.0],
        ],
    )
}

fn pack(volumes: Vec<Vec<EnvironmentSurfaceFace>>) -> FluidSurfaceMesh {
    let volumes: Vec<EnvironmentVolumeRecord> = volumes
        .into_iter()
        .map(|surface_faces| EnvironmentVolumeRecord {
            source_entity: 0,
            priority: 0,
            gravity: None,
            push: None,
            fluid: "water".to_string(),
            brushes: Vec::new(),
            surface_faces,
        })
        .collect();
    pack_fluid_surfaces(&volumes, &[], 2, None)
}

#[test]
fn volume_splits_into_one_unit_per_plane_across_materials_and_heights() {
    let mesh = pack(vec![
        vec![
            top(1, 0.0, 1.0),
            side(0, 0.0),
            top(0, 1.0, 1.0),
            side(0, 1.0),
        ],
        Vec::new(),
        vec![top(0, 5.0, 1.0), top(0, 6.0, 1.5)],
    ]);
    let slots: Vec<u32> = mesh.planes.iter().map(|plane| plane.slot).collect();
    assert_eq!(slots, [0, 0, 1, 1], "a dry volume takes no slot");
    let [sides, tops, low, high] = &mesh.planes[..] else {
        panic!("{} planes", mesh.planes.len());
    };
    assert_eq!(sides.outline.normal(), Vec3::Z);
    assert_eq!(sides.outline.as_unit().piece_ends, [4, 8]);
    // Both sides wear material 0, around the top packed between them.
    assert_eq!(sides.ranges.len(), 2);
    assert_eq!(tops.outline.normal(), Vec3::Y);
    assert_eq!(
        tops.ranges
            .iter()
            .map(|r| r.material_index)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(low.outline.bounds().1.y, 1.0);
    assert_eq!(high.outline.bounds().1.y, 1.5);
}

#[test]
fn planes_ranges_tile_every_volume_range_once() {
    let mesh = pack(vec![
        vec![
            top(1, 0.0, 1.0),
            side(0, 0.0),
            top(0, 1.0, 1.0),
            side(1, 1.0),
        ],
        vec![side(1, 0.0), top(1, 0.0, 2.0)],
    ]);
    for (slot, volume) in mesh.volumes.iter().enumerate() {
        let mut drawn: Vec<(u32, usize)> = mesh
            .planes
            .iter()
            .filter(|plane| plane.slot == slot as u32)
            .flat_map(|plane| &plane.ranges)
            .flat_map(|r| {
                (r.index_start..r.index_start + r.index_count).map(|i| (i, r.material_index))
            })
            .collect();
        drawn.sort_unstable();
        let whole: Vec<(u32, usize)> = volume
            .material_ranges
            .iter()
            .flat_map(|r| {
                (r.index_start..r.index_start + r.index_count).map(|i| (i, r.material_index))
            })
            .collect();
        assert_eq!(drawn, whole, "slot {slot}");
    }
}

#[test]
fn faces_back_to_back_in_one_plane_share_a_unit() {
    let mut turned = side(0, 1.0);
    turned.vertices.reverse();
    let mesh = pack(vec![vec![side(0, 0.0), turned]]);
    assert_eq!(mesh.planes.len(), 1);
    assert_eq!(mesh.planes[0].ranges.len(), 1);
}
