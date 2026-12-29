// Planned mesh instances for tests of which lights take a shadow slot.
// See: context/lib/testing_guide.md §4

use glam::{Mat4, Vec3};
use postretro_render_cpu::mesh_instances::{
    MeshFramePlan, MeshPaletteCacheKey, MirrorReach, ModelDrawGroup, PlannedInstance,
};
use postretro_render_data::cone_frustum::Aabb;

/// One planned world instance with unit bounds at `at`, reached by the
/// mirror as `mirror` says.
pub(super) fn planned_instance(at: Vec3, mirror: MirrorReach) -> PlannedInstance {
    PlannedInstance {
        transform: Mat4::from_translation(at),
        shadow_bias_scale: 1.0,
        palette_base: 0,
        fade_owner: postretro_model::fade_store::FadeOwner::Entity(1),
        palette_cache_key: MeshPaletteCacheKey::Entity(1),
        bounds: Aabb {
            min: Vec3::splat(-0.5),
            max: Vec3::splat(0.5),
        },
        sample: postretro_model::sample_params::MeshSampleParams::stateless(0.0),
        pose_inputs: None,
        resample: true,
        forward_visible: !mirror.is_only(),
        dynamic_shadow_visible: !mirror.is_only(),
        mirror,
        ghost_look: None,
        glow: None,
        skips_near_dissolve: false,
    }
}

pub(super) fn world_plan(instances: Vec<PlannedInstance>) -> MeshFramePlan {
    MeshFramePlan {
        instance_count: instances.len() as u32,
        groups: vec![ModelDrawGroup {
            model: postretro_model::ModelHandle::from("grunt"),
            instance_offset: 0,
            instances,
        }],
        dropped: 0,
    }
}
