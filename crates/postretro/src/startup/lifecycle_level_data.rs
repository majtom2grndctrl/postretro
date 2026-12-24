//! The installed level's host row: the CPU-resident world arrays the engine
//! keeps for the level's life, reported from install until unload drops it.
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_level_loader::LevelWorld;
use postretro_memory::HostRow;

/// Bytes `world`'s retained arrays hold reserved: each array's capacity times
/// its element size. Counts the geometry, spatial, lighting-index and entity
/// arrays the running level reads; not the heap behind an element (a face's
/// texture name, an entity's key-value strings) and not the optional baked
/// sections, which the renderer's install takes or the level keeps whole.
pub(super) fn level_data_bytes(world: &LevelWorld) -> u64 {
    fn reserved<T>(array: &Vec<T>) -> u64 {
        (array.capacity() as u64).saturating_mul(std::mem::size_of::<T>() as u64)
    }
    macro_rules! arrays {
        ($($array:expr),* $(,)?) => {
            0u64 $(.saturating_add(reserved(&$array)))*
        };
    }
    let fog_cell_masks = world.fog_cell_masks.as_ref().map_or(0, reserved);
    arrays!(
        world.vertices,
        world.indices,
        world.face_meta,
        world.cells,
        world.cell_portal_refs,
        world.cell_locator_nodes,
        world.portals,
        world.bvh.nodes,
        world.bvh.leaves,
        world.lights,
        world.light_influences,
        world.entity_shadow_lights,
        world.vertex_spec_owners,
        world.vertex_emissive_volumes,
        world.map_entities,
        world.trigger_volumes,
        world.blocking_volumes,
        world.fog_volumes,
        world.environment_push_forces,
    )
    .saturating_add(fog_cell_masks)
}

/// The row for an installed `world`, at its bytes now. The world's arrays do
/// not grow after install, so the figure holds until the row drops at unload.
pub(super) fn level_data_row(world: &LevelWorld) -> HostRow {
    let row = HostRow::new("level data", "world arrays");
    row.set_reserved(level_data_bytes(world));
    row
}

#[cfg(test)]
mod tests {
    use super::super::lifecycle_test_fixtures::{level_world, test_app};
    use super::*;

    #[test]
    fn level_data_host_row_tracks_loaded_payload() {
        let mut app = test_app();
        assert!(app.level_data_row.is_none(), "no level, no row");
        let world = level_world("level_data_row", 6);
        let expected = level_data_bytes(&world);
        let vertex_bytes = std::mem::size_of_val(world.vertices.as_slice()) as u64;
        assert!(vertex_bytes > 0, "the fixture has geometry");
        assert!(
            expected >= vertex_bytes,
            "the vertices alone are part of it"
        );
        let collision = crate::collision::CollisionWorld::from_level(&world)
            .expect("fixture collision mesh is valid");
        app.install_level_without_renderer(world, collision);

        let row = app
            .level_data_row
            .as_ref()
            .expect("an installed level reports its row");
        assert_eq!(row.reserved(), expected);
        assert!(
            postretro_memory::host_readings().contains(&postretro_memory::HostReading {
                owner: "level data".into(),
                name: "world arrays".into(),
                reserved_bytes: expected,
            }),
            "every snapshot reads the level's row"
        );
        eprintln!("[MemoryProof] level data row: {expected} B on the fixture level");
    }

    #[test]
    fn unloading_a_level_drops_its_level_data_row() {
        let mut app = test_app();
        let world = level_world("level_data_unload", 4);
        let collision = crate::collision::CollisionWorld::from_level(&world)
            .expect("fixture collision mesh is valid");
        app.install_level_without_renderer(world, collision);
        let watch = app
            .level_data_row
            .as_ref()
            .expect("an installed level reports its row")
            .watch();
        assert!(watch.is_reported());

        app.unload_level();

        assert!(app.level_data_row.is_none());
        assert!(!watch.is_reported(), "the row leaves with its level");
    }
}
