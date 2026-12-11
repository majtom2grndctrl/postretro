// Hand-built runtime cells, id-51 sets, fluid faces and placed probes for the probe-fit tests.
// See: context/lib/resource_management.md §5.3

use glam::Vec3;
use postretro_level_format::cell_residency_set::{CellResidencySetSection, ResidencyEntry};
use postretro_level_format::cells::{
    CELL_FLAG_DRAWABLE, CELL_FLAG_EXTERIOR, CELL_FLAG_SOLID, CellRecord, CellsSection,
};
use postretro_level_format::environment_volumes::{
    EnvironmentSurfaceFace, EnvironmentSurfaceVertex, EnvironmentVolumeRecord,
    EnvironmentVolumesSection,
};

use super::super::facing::Facing;
use super::super::placement::PlacedProbe;
use super::face_bounds::FaceBounds;

/// Each cell's edge along X: cell `i` spans `4i..4i + 4` m, 0..3 m high and
/// 0..4 m deep.
pub(super) const CELL_EDGE: f32 = 4.0;

/// What kind of cell a row of the strip is.
#[derive(Debug, Clone, Copy)]
pub(super) enum Kind {
    Open,
    Solid,
    Exterior,
}

/// A strip of cells along X, each holding `faces` consecutive world faces
/// (none for solid or exterior cells).
pub(super) fn strip(kinds: &[Kind], faces: u32) -> CellsSection {
    let mut next_face = 0;
    let cells = kinds
        .iter()
        .enumerate()
        .map(|(i, kind)| {
            let x = i as f32 * CELL_EDGE;
            let (flags, face_count) = match kind {
                Kind::Open => (CELL_FLAG_DRAWABLE, faces),
                Kind::Solid => (CELL_FLAG_SOLID, 0),
                Kind::Exterior => (CELL_FLAG_EXTERIOR, 0),
            };
            let face_start = next_face;
            next_face += face_count;
            CellRecord {
                bounds_min: [x, 0.0, 0.0],
                bounds_max: [x + CELL_EDGE, 3.0, CELL_EDGE],
                flags,
                face_start,
                face_count,
                portal_ref_start: 0,
                portal_ref_count: 0,
            }
        })
        .collect();
    CellsSection {
        cells,
        portal_refs: Vec::new(),
    }
}

/// `count` open cells in a strip, `faces` world faces each.
pub(super) fn open_strip(count: usize, faces: u32) -> CellsSection {
    strip(&vec![Kind::Open; count], faces)
}

/// Id 51 from each camera cell's `(cell, lead in metres)` entries, which
/// must already ascend by lead, then cell.
pub(super) fn residency(camera_entries: &[&[(u32, u32)]]) -> CellResidencySetSection {
    let mut offsets = vec![0];
    let mut entries = Vec::new();
    for camera in camera_entries {
        entries.extend(camera.iter().map(|&(cell_id, metres)| ResidencyEntry {
            lead: metres * 1024,
            cell_id,
        }));
        offsets.push(entries.len() as u32);
    }
    CellResidencySetSection {
        max_lead: 32 * 1024,
        offsets,
        entries,
    }
}

/// One fluid volume whose surface faces are horizontal quads at 1 m height
/// spanning `x0..x1` along X and 1..2 m along Z.
pub(super) fn fluid(spans: &[(f32, f32)]) -> EnvironmentVolumesSection {
    let vertex = |x: f32, z: f32| EnvironmentSurfaceVertex {
        position: [x, 1.0, z],
        uv: [0.0, 0.0],
    };
    EnvironmentVolumesSection {
        volumes: vec![EnvironmentVolumeRecord {
            source_entity: 1,
            priority: 0,
            gravity: None,
            push: None,
            fluid: "water".to_owned(),
            brushes: Vec::new(),
            surface_faces: spans
                .iter()
                .map(|&(x0, x1)| EnvironmentSurfaceFace {
                    texture_index: 0,
                    vertices: vec![
                        vertex(x0, 1.0),
                        vertex(x1, 1.0),
                        vertex(x1, 2.0),
                        vertex(x0, 2.0),
                    ],
                })
                .collect(),
        }],
        ..EnvironmentVolumesSection::default()
    }
}

/// A placed probe binding `fluid_faces` of volume 0 and `world_faces`.
pub(super) fn placed(fluid_faces: &[u32], world_faces: &[u32]) -> PlacedProbe {
    PlacedProbe {
        source_entity: 1,
        authored: false,
        box_min: [0.0; 3],
        box_max: [1.0; 3],
        capture_point: [0.5; 3],
        facing: Facing::Up,
        bound_area: 1.0,
        fluid_faces: fluid_faces.iter().map(|&face| (0, face)).collect(),
        world_faces: world_faces.to_vec(),
    }
}

/// A box from `min` to `max`.
pub(super) fn bounds(min: [f32; 3], max: [f32; 3]) -> FaceBounds {
    FaceBounds {
        min: Vec3::from(min),
        max: Vec3::from(max),
    }
}
