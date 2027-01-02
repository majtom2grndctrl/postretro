//! A level's cells laid out along x, for tests of what stands in which of them.

use glam::Vec3;
use postretro_level_loader::{
    CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld, PortalData,
};

/// Give `world` one cell between each two of `edges`, 10 m tall and deep, with
/// a portal wherever two open ones touch. A plane between two belongs to the
/// further one, and what lies past either end to the last cell there.
pub(crate) fn cells_in_a_row(world: &mut LevelWorld, edges: &[f32], solid: &[usize]) {
    let count = edges.len() - 1;
    let open = |cell: usize| !solid.contains(&cell);
    world.portals = (1..count)
        .filter(|&cell| open(cell - 1) && open(cell))
        .map(|cell| PortalData {
            polygon: [(0.0, -5.0), (10.0, -5.0), (10.0, 5.0), (0.0, 5.0)]
                .map(|(y, z)| Vec3::new(edges[cell], y, z))
                .to_vec(),
            front_cell: cell - 1,
            back_cell: cell,
        })
        .collect();
    world.has_portals = !world.portals.is_empty();
    world.cell_portal_refs.clear();
    world.cells = (0..count)
        .map(|cell| {
            let portal_ref_start = world.cell_portal_refs.len() as u32;
            let touching = world
                .portals
                .iter()
                .enumerate()
                .filter(|(_, portal)| portal.front_cell == cell || portal.back_cell == cell);
            let touching: Vec<u32> = touching.map(|(portal, _)| portal as u32).collect();
            world.cell_portal_refs.extend(&touching);
            CellData {
                bounds_min: Vec3::new(edges[cell], 0.0, -5.0),
                bounds_max: Vec3::new(edges[cell + 1], 10.0, 5.0),
                face_start: 0,
                face_count: 0,
                portal_ref_start,
                portal_ref_count: touching.len() as u32,
                is_solid: !open(cell),
                is_exterior: false,
                is_drawable: false,
            }
        })
        .collect();
    let last = count - 1;
    world.cell_locator_nodes = (0..last)
        .map(|node| CellLocatorNodeData {
            plane_normal: Vec3::X,
            plane_distance: edges[node + 1],
            front: if node + 1 == last {
                CellLocatorChild::Cell(last)
            } else {
                CellLocatorChild::Node(node + 1)
            },
            back: CellLocatorChild::Cell(node),
        })
        .collect();
    world.cell_locator_root = match last {
        0 => CellLocatorChild::Cell(0),
        _ => CellLocatorChild::Node(0),
    };
}
