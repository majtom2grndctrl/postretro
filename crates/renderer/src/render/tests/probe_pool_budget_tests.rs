// Binding budgets of the probe readers the slot-indexed pools added
// storage to: the glossy overlay's probe group and the floor march's level
// group (reflection-probe-streaming AC 36). Fluid's and the sums pass's sit
// beside their pipelines' other budgets in `pipeline_budget_tests.rs`.
// See: context/lib/rendering_pipeline.md §10

use super::super::*;
use super::pipeline_budget_tests::stage_inventory;

// AC 36 (reflection-probe-streaming): the glossy overlay's probe group reads
// the world pool's table and sums as fragment storage sized to the pool, and
// its slot map in the vertex stage alone; the overlay's other groups
// (camera, forward's material, its inputs) add no storage. Both stages stay
// within the downlevel defaults.
#[test]
fn glossy_overlay_bindings_stay_within_limits() {
    use crate::render::glossy_overlay::{
        glossy_overlay_inputs_layout_entries, glossy_overlay_probe_layout_entries,
    };
    let groups: [Vec<wgpu::BindGroupLayoutEntry>; 4] = [
        uniform_bind_group_layout_entries().to_vec(),
        material_bind_group_layout_entries().to_vec(),
        glossy_overlay_probe_layout_entries().to_vec(),
        glossy_overlay_inputs_layout_entries().to_vec(),
    ];
    let inventory = |stage| -> Vec<[u32; 4]> {
        groups
            .iter()
            .map(|entries| stage_inventory(entries, stage))
            .collect()
    };
    let fragment = inventory(wgpu::ShaderStages::FRAGMENT);
    assert_eq!(
        fragment[2],
        [2, 2, 0, 0],
        "probe group: two arrays, table and sums"
    );
    let vertex = inventory(wgpu::ShaderStages::VERTEX);
    assert_eq!(vertex[2], [0, 1, 0, 0], "probe group: the world slot map");
    let limits = wgpu::Limits::default();
    for stage in [&fragment, &vertex] {
        let total = |slot: usize| stage.iter().map(|group| group[slot]).sum::<u32>();
        assert!(total(0) <= limits.max_sampled_textures_per_shader_stage);
        assert!(total(1) <= limits.max_storage_buffers_per_shader_stage);
        assert!(total(2) <= limits.max_uniform_buffers_per_shader_stage);
        assert!(total(3) <= limits.max_samplers_per_shader_stage);
    }
    assert_eq!(
        fragment.iter().map(|group| group[1]).sum::<u32>(),
        2,
        "the overlay's fragment storage: the world table and sums"
    );
}

// AC 36: the floor march's level group adds the world slot map to its vertex
// stage alone; its fragment bindings are unchanged.
#[test]
fn glossy_floor_march_bindings_stay_within_limits() {
    use crate::render::glossy_floor::{
        glossy_floor_level_layout_entries, glossy_floor_scene_layout_entries,
    };
    let groups: [Vec<wgpu::BindGroupLayoutEntry>; 4] = [
        uniform_bind_group_layout_entries().to_vec(),
        material_bind_group_layout_entries().to_vec(),
        glossy_floor_scene_layout_entries().to_vec(),
        glossy_floor_level_layout_entries().to_vec(),
    ];
    let inventory = |stage| -> Vec<[u32; 4]> {
        groups
            .iter()
            .map(|entries| stage_inventory(entries, stage))
            .collect()
    };
    let fragment = inventory(wgpu::ShaderStages::FRAGMENT);
    assert_eq!(
        fragment[3],
        [1, 0, 1, 1],
        "chain, march uniform and sampler"
    );
    let vertex = inventory(wgpu::ShaderStages::VERTEX);
    assert_eq!(vertex[3][1], 1, "the world slot map");
    let limits = wgpu::Limits::default();
    for stage in [&fragment, &vertex] {
        let total = |slot: usize| stage.iter().map(|group| group[slot]).sum::<u32>();
        assert!(total(1) <= limits.max_storage_buffers_per_shader_stage);
        assert!(total(2) <= limits.max_uniform_buffers_per_shader_stage);
    }
}

// The fluid reflection pass's vertex stage reads the water slot map alone,
// in its group 3; its fragment bindings are unchanged.
#[test]
fn fluid_reflection_pass_vertex_storage_is_the_water_slot_map() {
    let groups = fluid_surface::fluid_reflection_pipeline_bind_group_layout_entries();
    let vertex: Vec<[u32; 4]> = groups
        .iter()
        .map(|entries| stage_inventory(entries, wgpu::ShaderStages::VERTEX))
        .collect();
    assert_eq!(
        vertex.iter().map(|group| group[1]).collect::<Vec<_>>(),
        [0, 0, 0, 1],
        "the reflection pass's vertex storage: the water slot map"
    );
}

// The world pool at its ceiling: its table and sums, storage sized to the
// pool, fit a downlevel storage binding.
#[test]
fn the_world_pool_tables_fit_a_storage_binding_at_the_ceiling() {
    use postretro_level_format::reflection_probes::ReflectionProbeClass;
    use postretro_render_cpu::fluid_surface::reflection::{
        world_probe_sums_bytes, world_probe_table_bytes,
    };
    let limits = wgpu::Limits::default();
    let ceiling =
        postretro_render_cpu::reflection_probe_pool::class_ceiling(ReflectionProbeClass::World);
    for bytes in [
        world_probe_table_bytes(ceiling),
        world_probe_sums_bytes(ceiling),
    ] {
        assert!(bytes as u64 <= limits.max_storage_buffer_binding_size);
    }
}
