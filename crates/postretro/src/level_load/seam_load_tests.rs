use std::sync::Arc;

use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_level_format::seam_windows::{SeamWindowRecord, SeamWindowsSection};
use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord};
use postretro_level_loader::{HandOut, LevelWorld};
use postretro_render_cpu::sh_residency::ShResidencyPlan;

use super::*;
use crate::level_load::LevelPrepInputs;
use crate::level_load::test_support::{inputs_for, no_prm_root, run_prep, test_pool};

const MISSING_MODEL: &str = "models/no-such-model.glb";

fn seam(name: &str) -> SeamRecord {
    SeamRecord {
        source_entity: 0,
        name: name.to_owned(),
        target: "beyond".to_owned(),
        activation: SeamActivation::Touch,
        mode: SeamMode::Seamless,
        enabled_on_spawn: true,
        brushes: Vec::new(),
        landmark_origin: [0.0; 3],
        landmark_yaw: 0.0,
        on_arrive: String::new(),
    }
}

/// Three seams, the second's window holding no SH where the whole map holds one
/// slot. The first has no window, and the last has one but is classic.
fn add_window(world: &mut LevelWorld) {
    world.seams.seams = vec![seam("other"), seam("gate"), seam("classic")];
    world.seams.seams[2].mode = SeamMode::Classic;
    let manifest = world.sh_stream_manifest().expect("its SH streams");
    let mut sh_bound = manifest.cluster_directory().mandatory_bound.clone();
    for entry in &mut sh_bound {
        entry.worst_dense_slots = 0;
    }
    let window = |seam_index| SeamWindowRecord {
        seam_index,
        seam_cells: vec![0],
        region_cells: vec![0],
        window_cells: vec![0],
        sh_bound: sh_bound.clone(),
        lightmap_layers: PerPool::default(),
    };
    world.seam_windows = Some(SeamWindowsSection {
        records: vec![window(1), window(2)],
    });
}

/// The one-cluster level's SH plan and what its load told, prepared for
/// `through`.
fn prepared(
    through: Option<&str>,
    edit: impl FnOnce(&mut LevelPrepInputs),
) -> (ShResidencyPlan, Option<Arc<SeamLoad>>) {
    let (_dir, path) = crate::sh_streaming::sync_manifest_test_fixture::write_one_cluster_prl();
    let mut inputs = inputs_for(&path, &no_prm_root());
    inputs.through_seam = through.map(Arc::from);
    inputs.hooks.edit_world = Some(add_window);
    edit(&mut inputs);
    let (prep, outcome, _progress) = run_prep(&test_pool(), inputs);
    let gpu = outcome.expect("the level prepares").gpu;
    let gpu = gpu.expect("a load that builds no set keeps its GPU products");
    (gpu.sh_residency.expect("its SH streams"), prep.seam_load())
}

#[test]
fn a_load_through_a_seam_sizes_its_first_sh_pool_from_its_window_there() {
    let (plan, told) = prepared(Some("gate"), |_| {});
    let (whole, _) = prepared(None, |_| {});
    let Some(SeamLoad::Windowed(load)) = told.as_deref() else {
        panic!("it has a window: {told:?}");
    };
    assert_eq!(plan.first_pool_bound.as_ref(), Some(&load.window.pools.sh));
    assert_eq!(load.window.pools.sh.dense_slots, 0);
    assert_eq!(plan.pool_bound, whole.pool_bound, "its own bound stands");
    assert_eq!(plan.pool_bound.dense_slots, 1);
    assert!(load.price().own.total() > 0);
    assert!(!load.is_lower_bound());
}

#[test]
fn a_load_through_no_seam_tells_nothing_and_is_made_as_ever() {
    let (plan, told) = prepared(None, |_| {});
    assert_eq!(plan.first_pool_bound, None);
    assert_eq!(told, None);
}

#[test]
fn a_seam_the_level_has_no_window_at_is_told_and_sizes_nothing() {
    for seam in ["other", "classic", "elsewhere"] {
        let (plan, told) = prepared(Some(seam), |_| {});
        assert_eq!(told.as_deref(), Some(&SeamLoad::NoWindow), "{seam}");
        assert_eq!(plan.first_pool_bound, None);
    }
}

#[test]
fn a_model_that_cannot_be_read_leaves_the_price_a_lower_bound() {
    fn missing_model() -> MapEntityRecord {
        MapEntityRecord {
            classname: "prop_mesh".to_owned(),
            key_values: vec![("model".to_owned(), MISSING_MODEL.to_owned())],
            ..MapEntityRecord::default()
        }
    }
    let (_, told) = prepared(Some("gate"), |inputs| {
        inputs.hooks.edit_world = Some(|world| {
            add_window(world);
            world.map_entities.push(missing_model());
        });
        inputs.hooks.edit_hand_out = Some(|hand_out| {
            if let HandOut::Entities(entities) = hand_out {
                Arc::make_mut(entities).map_entities.push(missing_model());
            }
        });
    });
    let Some(SeamLoad::Windowed(load)) = told.as_deref() else {
        panic!("it has a window: {told:?}");
    };
    assert!(load.is_lower_bound());
}
