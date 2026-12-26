// Renderer unit tests (split from the original `mod tests`).
// See: context/lib/testing_guide.md

use super::super::*;
use glam::Mat4;
use postretro_model::{ModelHandle, sample_params::MeshSampleParams};
use postretro_render_cpu::mesh_instances::{JointCounts, MeshInstanceInput, MeshPaletteCacheKey};
use postretro_render_data::cone_frustum::Aabb;

// Regression guard for the exact bug this fix closes: the renderer must thread
// the renderer-owned `ambient_floor` into the mesh `write_light_params` call so
// the diagnostics ambient-floor slider reaches skinned meshes (it was silently
// dropped, leaving shadowed mesh faces black). A behavioral assertion needs a
// GPU, so this pins the call-site source: if the `ambient_floor` argument is
// removed or renamed, the contract fails here before it reaches a frame.
//
// After the boot/full renderer split (`FullRenderer`), `mesh_pass`/`ambient_floor`
// moved off `self` into the destructured `full` local, so the call site reads
// `full.mesh_pass.write_light_params(... full.ambient_floor ...)`.
#[test]
fn renderer_threads_ambient_floor_into_mesh_write_light_params() {
    let src = include_str!("../renderer_render_frame.rs");
    let call = src
        .split("mesh_pass.write_light_params(")
        .nth(1)
        .expect("mesh_pass.write_light_params call site must exist");
    let args = call
        .split_once(");")
        .expect("call must terminate with );")
        .0;
    assert!(
        args.contains("ambient_floor"),
        "mesh write_light_params call must pass the renderer ambient_floor (the \
             ambient-floor slider must reach skinned meshes)",
    );
}

#[test]
fn frame_plan_routes_viewmodels_away_from_shadow_depth() {
    struct TestJoints;

    impl JointCounts for TestJoints {
        fn joint_count(&self, _model: &ModelHandle) -> Option<u32> {
            Some(1)
        }

        fn model_bounds(&self, _model: &ModelHandle) -> Aabb {
            Aabb::default()
        }
    }

    fn instance(model: &str, seed: u32, is_viewmodel: bool) -> MeshInstanceInput {
        MeshInstanceInput {
            model: ModelHandle::from(model),
            transform: Mat4::IDENTITY,
            shadow_bias_scale: 1.0,
            fade_owner: postretro_model::fade_store::FadeOwner::Entity(seed),
            palette_cache_key: MeshPaletteCacheKey::Entity(seed),
            sample: MeshSampleParams::stateless(0.0),
            pose_inputs: None,
            resample: true,
            forward_visible: true,
            dynamic_shadow_visible: !is_viewmodel,
            mirror: postretro_render_cpu::mesh_instances::MirrorReach::Hidden,
            glow: None,
            presentation: if is_viewmodel {
                postretro_render_cpu::mesh_instances::MeshPresentation::Viewmodel
            } else {
                postretro_render_cpu::mesh_instances::MeshPresentation::World
            },
        }
    }

    let plans = mesh_instances::plan_mesh_frame_plans(
        &[
            instance("world-body", 1, false),
            instance("world-weapon", 2, false),
            instance("viewmodel-weapon", 3, true),
        ],
        &[],
        &TestJoints,
    );
    let (shadow_depth_plan, viewmodel_plan) =
        super::super::renderer_render_frame::mesh_frame_plans_for_passes(Some(&plans));
    let shadow_depth_plan = shadow_depth_plan.expect("world instances require a shadow plan");
    let viewmodel_plan = viewmodel_plan.expect("viewmodel instance requires a viewmodel plan");

    fn models(plan: &mesh_instances::MeshFramePlan) -> Vec<&str> {
        plan.groups
            .iter()
            .map(|group| group.model.as_str())
            .collect::<Vec<_>>()
    }
    assert_eq!(models(shadow_depth_plan), ["world-body", "world-weapon"]);
    assert_eq!(models(viewmodel_plan), ["viewmodel-weapon"]);
    assert_eq!(shadow_depth_plan.instance_count, 2);
    assert_eq!(viewmodel_plan.instance_count, 1);
    assert_eq!(viewmodel_plan.groups[0].instance_offset, 2);

    // Shadow recorders consume `shadow_depth_plan`, which comes only from the
    // world partition. The viewmodel has no route into that plan.
    assert!(
        !models(shadow_depth_plan).contains(&"viewmodel-weapon"),
        "viewmodel instances must be structurally excluded before shadow recording"
    );
}

// Regression: the forward "Textured Pipeline Layout" grew a fragment-stage
// sampled-texture binding (originally the SH direct atlas, group-3 binding 15;
// that slot now holds the id-59 depth tiles at binding 18, and binding 15 is
// VERTEX-only in the shared layout) but the
// hand-maintained device-limit constant was not bumped, so
// create_pipeline_layout panicked at launch — uncatchable in CI, which has no
// GPU. This re-derives the requested limit from the same GPU-free BGL builders
// the pipeline layout is composed from, asserting the actual binding count
// stays within the 16-texture design budget (the Metal/WebGPU spec floor).
// Mirrors `sh_volume::group3_shader_bindings_are_represented_by_rust_layout`.
#[cfg(debug_assertions)]
#[test]
fn forward_pipeline_sampled_texture_request_matches_bgl_definitions() {
    // This is also the complete group inventory used by the device request;
    // its array length is shared with actual forward pipeline construction.
    assert_eq!(FORWARD_BIND_GROUP_COUNT, 7);
    for cube in [false, true] {
        let actual: u32 = forward_bind_group_layout_entries(cube)
            .iter()
            .map(|entries| fragment_sampled_textures(entries))
            .sum();
        assert_eq!(actual, forward_pipeline_sampled_texture_count(cube));
        assert!(actual <= FORWARD_SAMPLED_TEXTURE_BUDGET);
    }
    // The forward pipeline layout (see `create_pipeline_layout`) composes
    // exactly these seven BGLs in this group order. Counting fragment-visible
    // texture entries across them is how wgpu charges
    // `max_sampled_textures_per_shader_stage`. Group 5's count is
    // feature-conditional, so check both variants from the same builders.
    //
    // `cube_array_supported = true`: Group 5 carries 4 sampled textures — spot
    // depth array (b0), SDF shadow factor (b3), SDF scene depth (b4), and the
    // dynamic point-light cube depth (b5). Total forward sampled textures: 16.
    //
    // `cube_array_supported = false`: binding 5 is omitted, so Group 5 carries
    // 3 and the total is 15. The forward + fog pipelines then build from a
    // group-5 BGL WITHOUT the cube entry (the no-cube shader variants drop the
    // matching declaration), so point shadows disable cleanly with no panic.
    let per_group = |cube_array_supported: bool| {
        [
            fragment_sampled_textures(&uniform_bind_group_layout_entries()), // group 0
            fragment_sampled_textures(&material_bind_group_layout_entries()), // group 1
            fragment_sampled_textures(&lighting_bind_group_layout_entries()), // group 2
            fragment_sampled_textures(&sh_volume::sh_bind_group_layout_entries()), // group 3
            fragment_sampled_textures(&crate::lighting::lightmap::bind_group_layout_entries()), // group 4
            fragment_sampled_textures(&SpotShadowPool::bind_group_layout_entries(
                cube_array_supported,
            )), // group 5
            fragment_sampled_textures(
                &crate::lighting::lightmap::block_table_bind_group_layout_entries(),
            ), // group 6
        ]
    };

    // Group 3's three fragment textures are the total atlas, depth moments and
    // id-59 depth tiles. The direct atlas (15) is VERTEX-only in this shared
    // layout, so the tiles take its fragment slot and the totals hold.
    let group3_fragment_textures: Vec<u32> = sh_volume::sh_bind_group_layout_entries()
        .iter()
        .filter(|entry| {
            entry.visibility.contains(wgpu::ShaderStages::FRAGMENT)
                && matches!(entry.ty, wgpu::BindingType::Texture { .. })
        })
        .map(|entry| entry.binding)
        .collect();
    assert_eq!(
        group3_fragment_textures,
        [
            postretro_render_cpu::sh_volume::BIND_SH_TOTAL_ATLAS,
            postretro_render_cpu::sh_volume::BIND_SH_DEPTH_MOMENTS,
            postretro_render_cpu::sh_volume::BIND_SH_DEPTH_TILES,
        ]
    );

    // Supported: Group 5 = 4, total = 16.
    let supported = per_group(true);
    assert_eq!(
        supported,
        [0, 4, 0, 3, 5, 4, 0],
        "forward BGL texture inventory changed (CUBE_ARRAY supported)"
    );
    let derived_supported: u32 = supported.iter().sum();
    assert_eq!(derived_supported, 16);
    assert_eq!(
        forward_pipeline_sampled_texture_count(true),
        derived_supported
    );

    // Unsupported: Group 5 = 3 (no cube entry), total = 15. The group-5 BGL
    // builder must omit binding 5 — pin both the count and the absence.
    let unsupported = per_group(false);
    assert_eq!(
        unsupported,
        [0, 4, 0, 3, 5, 3, 0],
        "forward BGL texture inventory changed (CUBE_ARRAY absent)"
    );
    let derived_unsupported: u32 = unsupported.iter().sum();
    assert_eq!(derived_unsupported, 15);
    assert_eq!(
        derived_supported - derived_unsupported,
        1,
        "cube-array support should still add exactly one sampled texture"
    );
    assert_eq!(
        derived_supported, 16,
        "emissive must raise the cube-array forward sampled-texture count to exactly 16"
    );
    assert_eq!(
        derived_unsupported, 15,
        "emissive must raise the no-cube forward sampled-texture count to exactly 15"
    );
    assert_eq!(
        forward_pipeline_sampled_texture_count(false),
        derived_unsupported
    );
    let no_cube_entries = SpotShadowPool::bind_group_layout_entries(false);
    assert!(
        no_cube_entries.iter().all(|e| e.binding != 5),
        "no-CUBE_ARRAY group-5 BGL must omit binding 5 (the CubeArray cube depth)"
    );
    assert_eq!(
        no_cube_entries.len(),
        5,
        "no-CUBE_ARRAY group-5 BGL must carry exactly 5 entries (bindings 0..=4)"
    );
    // And the supported variant DOES carry binding 5.
    assert!(
        SpotShadowPool::bind_group_layout_entries(true)
            .iter()
            .any(|e| e.binding == 5),
        "CUBE_ARRAY group-5 BGL must include binding 5 (the CubeArray cube depth)"
    );

    // 16 is the design budget: the WebGPU spec floor and Metal's hard ceiling.
    // If the derived count exceeds 16, switch to bindless (TEXTURE_BINDING_ARRAY)
    // rather than raising REQUIRED_SAMPLED_TEXTURES in the device limit request.
    assert!(
        derived_supported <= 16,
        "forward pipeline sampled-texture count ({derived_supported}) exceeds the Metal/WebGPU spec floor of 16; \
             use bindless (TEXTURE_BINDING_ARRAY) rather than raising this limit"
    );
}

#[test]
fn disabled_world_render_resets_spot_entity_diagnostics() {
    let frame = include_str!("../renderer_render_frame.rs");
    let disabled = frame
        .split_once("if !render_world {")
        .unwrap()
        .1
        .split_once("\n        }")
        .unwrap()
        .0;
    assert!(disabled.contains("full.spot_entity_occluders_submitted = 0;"));
    assert!(disabled.contains("full.promoted_entity_occluders_submitted = 0;"));
}

// Regression: billboard SH, direct scatter, dynamic diffuse, and isotropic
// static specular run in `vs_main`; shimmer static specular runs in `fs_main`.
// The group-6 instance storage buffer is VERTEX-read. wgpu charges
// `max_storage_buffers_per_shader_stage` against the BGL entry set per stage —
// every VERTEX-visible storage entry in the Billboard Pipeline Layout counts,
// whether or not vs_main reads it. The hoist initially left the three group-3
// anim/scripted-light storage buffers marked VERTEX-visible, pushing the count
// to 9 > the downlevel-default 8 and crashing `create_pipeline_layout` on real
// GPUs ("Too many bindings of type StorageBuffers in Stage VERTEX") —
// uncatchable in CI, which has no GPU. This re-derives the count from the same
// GPU-free BGL builders the layout is composed from and pins it at <= 8. Mirrors
// `forward_pipeline_sampled_texture_request_matches_bgl_definitions`.
#[cfg(debug_assertions)]
#[test]
fn billboard_pipeline_vertex_storage_request_matches_bgl_definitions() {
    // The Billboard Pipeline Layout (see `smoke::SmokePass::new`) composes
    // exactly these BGLs in this group order: 0 camera, 1 sheet, 2 lighting,
    // 3 SH volume, 6 instance (groups 4 and 5 are empty `None` slots). Counting
    // VERTEX-visible storage entries across them is how wgpu charges
    // `max_storage_buffers_per_shader_stage`.
    let per_group = [
        vertex_storage_buffers(&uniform_bind_group_layout_entries()), // group 0
        vertex_storage_buffers(&smoke::sprite_sheet_bind_group_layout_entries()), // group 1
        vertex_storage_buffers(&lighting_bind_group_layout_entries()), // group 2
        vertex_storage_buffers(&sh_volume::sh_bind_group_layout_entries()), // group 3
        vertex_storage_buffers(&smoke::sprite_instance_bind_group_layout_entries()), // group 6
    ];
    // Per-group expectations document the inventory; if a BGL drifts, the failing
    // index points straight at the group. Group 2 contributes its five storage
    // light/chunk buffers (lights, light_influence, spec_lights, chunk_offsets,
    // chunk_indices); group 6 contributes the one sprite instance buffer. Group 3
    // (SH volume) contributes ZERO — its three anim/scripted-light storage buffers
    // are FRAGMENT | COMPUTE only, NOT VERTEX, because vs_main never reads them.
    // If a group-3 storage entry regains VERTEX visibility this index flips to a
    // nonzero count and the budget assert below fails before a real GPU would.
    assert_eq!(
        per_group,
        [0, 0, 5, 0, 1],
        "billboard BGL vertex storage-buffer inventory changed"
    );

    let derived: u32 = per_group.iter().sum();
    // The aggregation helper must agree with the hand-summed inventory above.
    assert_eq!(billboard_pipeline_vertex_storage_buffer_count(), derived);
    // 8 is the downlevel/WebGPU-default ceiling. If the derived count exceeds 8,
    // trim VERTEX visibility from storage entries vs_main does not read, or
    // consolidate buffers — do NOT raise max_storage_buffers_per_shader_stage in
    // the device limit request (it breaks modest-spec adapters the engine targets).
    assert!(
        derived <= 8,
        "billboard pipeline VERTEX-visible storage-buffer count ({derived}) exceeds the \
             downlevel-default max_storage_buffers_per_shader_stage of 8; trim VERTEX \
             visibility or consolidate rather than raising the limit"
    );
}

// Shimmer evaluates the static chunk-light list in `fs_main`. The shared BGLs
// already carry group 2's five light/chunk storage entries and group 3's three
// animated/scripted-light storage entries at FRAGMENT visibility; asserting the
// exact layout-derived count catches a new entry or widened visibility before a
// real GPU rejects the pipeline at the WebGPU downlevel limit of eight.
#[cfg(debug_assertions)]
#[test]
fn billboard_pipeline_fragment_storage_request_matches_bgl_definitions() {
    let per_group = [
        fragment_storage_buffers(&uniform_bind_group_layout_entries()), // group 0
        fragment_storage_buffers(&smoke::sprite_sheet_bind_group_layout_entries()), // group 1
        fragment_storage_buffers(&lighting_bind_group_layout_entries()), // group 2
        fragment_storage_buffers(&sh_volume::sh_bind_group_layout_entries()), // group 3
        fragment_storage_buffers(&smoke::sprite_instance_bind_group_layout_entries()), // group 6
    ];
    assert_eq!(
        per_group,
        [0, 0, 5, 3, 0],
        "billboard BGL fragment storage-buffer inventory changed"
    );

    let derived: u32 = per_group.iter().sum();
    assert_eq!(billboard_pipeline_fragment_storage_buffer_count(), derived);
    assert_eq!(
        derived, 8,
        "shimmer consumes the full downlevel fragment budget"
    );
}

/// Binding 17 is VERTEX-only so it must not move forward's already-full
/// fragment inventory, while billboard's VERTEX inventory stays below the
/// same WebGPU/Metal 16-texture ceiling.
#[cfg(debug_assertions)]
#[test]
fn billboard_pipeline_vertex_sampled_texture_budget_includes_scatter_only_in_vertex_stage() {
    let per_group = [
        vertex_sampled_textures(&uniform_bind_group_layout_entries()),
        vertex_sampled_textures(&smoke::sprite_sheet_bind_group_layout_entries()),
        vertex_sampled_textures(&lighting_bind_group_layout_entries()),
        vertex_sampled_textures(&sh_volume::sh_bind_group_layout_entries()),
        vertex_sampled_textures(&smoke::sprite_instance_bind_group_layout_entries()),
    ];
    // Group 3: total atlas, depth moments, depth tiles, direct atlas, scatter.
    assert_eq!(per_group, [0, 0, 0, 5, 0]);
    let total: u32 = per_group.iter().sum();
    assert_eq!(billboard_pipeline_vertex_sampled_texture_count(), total);
    assert!(total <= 16);

    let scatter = sh_volume::sh_bind_group_layout_entries()
        .into_iter()
        .find(|entry| {
            entry.binding == postretro_render_cpu::sh_volume::BIND_BILLBOARD_DIRECT_SCATTER
        })
        .expect("shared group 3 must bind billboard direct scatter at 17");
    assert_eq!(scatter.visibility, wgpu::ShaderStages::VERTEX);
    assert_eq!(forward_pipeline_sampled_texture_count(true), 16);
}

// The fluid surface pipeline shades runtime lights per fragment (baked SH is
// read in `vs_main`) on the billboard's shared camera, lighting and SH groups, which already hold the whole FRAGMENT
// storage budget. Its world-material, per-volume parameter and scene-input
// groups must therefore add no storage buffer; derived from the same GPU-free
// builders the layout is created from, so a widened entry fails here before a
// real GPU.
#[cfg(debug_assertions)]
#[test]
fn fluid_pipeline_fragment_storage_request_matches_bgl_definitions() {
    let groups = fluid_surface::fluid_pipeline_bind_group_layout_entries();
    let per_group: Vec<u32> = groups
        .iter()
        .map(|entries| fragment_storage_buffers(entries))
        .collect();
    // 0 camera, 1 world material, 2 lighting, 3 SH volume, 4 per-volume params,
    // 5 scene inputs.
    assert_eq!(
        per_group,
        [0, 0, 5, 3, 0, 0],
        "fluid BGL fragment storage-buffer inventory changed"
    );
    let derived: u32 = per_group.iter().sum();
    assert_eq!(
        fluid_surface::fluid_pipeline_stage_count(fragment_storage_buffers),
        derived
    );
    assert_eq!(
        derived, 8,
        "the fluid pipeline sits exactly at the downlevel fragment storage limit"
    );
    // Same shared groups as the billboard pipeline.
    assert_eq!(derived, billboard_pipeline_fragment_storage_buffer_count());
}

#[cfg(debug_assertions)]
#[test]
fn fluid_pipeline_vertex_storage_and_sampled_textures_stay_within_limits() {
    let groups = fluid_surface::fluid_pipeline_bind_group_layout_entries();
    let per_group = |count: fn(&[wgpu::BindGroupLayoutEntry]) -> u32| -> Vec<u32> {
        groups.iter().map(|entries| count(entries)).collect()
    };

    // Group 2's light/chunk buffers are VERTEX | FRAGMENT for billboards; the
    // fluid vertex stage reads none of them but is still charged for them.
    // Group 4's water slot map is the one the vertex stage reads: 5 → 6 of 8.
    let vertex_storage = per_group(vertex_storage_buffers);
    assert_eq!(vertex_storage, [0, 0, 5, 0, 1, 0]);
    assert_eq!(vertex_storage.iter().sum::<u32>(), 6);
    assert!(vertex_storage.iter().sum::<u32>() <= 8);

    // Albedo, emissive, specular and normal (group 1), the SH atlas, depth
    // moments and depth tiles (group 3; the direct atlas is VERTEX-only
    // there), the reflection probe array and its
    // distance array (group 4), and scene depth for depth fog and the
    // screen-space reflection target (group 5): 11 of the 16.
    let fragment_sampled = per_group(fragment_sampled_textures);
    assert_eq!(fragment_sampled, [0, 4, 0, 3, 2, 2]);
    let fragment_total: u32 = fragment_sampled.iter().sum();
    assert_eq!(fragment_total, 11);
    assert_eq!(
        fluid_surface::fluid_pipeline_stage_count(fragment_sampled_textures),
        fragment_total
    );
    assert!(fragment_total <= FORWARD_SAMPLED_TEXTURE_BUDGET);

    // Group 3's VERTEX-visible textures, the depth tiles and billboard
    // scatter volume included.
    let vertex_sampled = per_group(vertex_sampled_textures);
    assert_eq!(vertex_sampled, [0, 0, 0, 5, 0, 0]);
    assert!(vertex_sampled.iter().sum::<u32>() <= 16);
}

// The reflection probes contribute exactly one fragment uniform (the share
// table, in group 4 beside the params window) and no sampler: the probe array
// and the distance array both sample through the SH atlas sampler of group 3.
// The screen-space reflection target adds one sampled texture to group 5 and
// reads through that same sampler. Storage stays at 8.
#[cfg(debug_assertions)]
#[test]
fn fluid_pipeline_fragment_uniforms_and_samplers_stay_within_limits() {
    let groups = fluid_surface::fluid_pipeline_bind_group_layout_entries();
    let fragment: Vec<[u32; 4]> = groups
        .iter()
        .map(|entries| stage_inventory(entries, wgpu::ShaderStages::FRAGMENT))
        .collect();
    // (sampled textures, storage buffers, uniform buffers, samplers) per group:
    // 0 camera, 1 world material, 2 lighting, 3 SH volume, 4 per-volume params
    // and probes, 5 scene inputs.
    assert_eq!(
        fragment,
        [
            [0, 0, 1, 0],
            [4, 0, 1, 1],
            [0, 5, 1, 0],
            [3, 3, 1, 1],
            [2, 0, 3, 0],
            [2, 0, 1, 0],
        ],
        "fluid FRAGMENT bindings changed"
    );
    let total = |slot: usize| fragment.iter().map(|group| group[slot]).sum::<u32>();
    assert_eq!(
        total(2),
        8,
        "six uniforms before probes, plus the share table and the live-lighting sums"
    );
    assert_eq!(
        total(0),
        11,
        "eight sampled textures before probes, plus the probe and distance arrays and the \
         reflection target"
    );
    assert_eq!(total(1), 8, "the probes add no storage buffer");
    assert_eq!(total(3), 2, "the probes add no sampler");
    let limits = wgpu::Limits::default();
    assert!(total(0) <= limits.max_sampled_textures_per_shader_stage);
    assert!(total(1) <= limits.max_storage_buffers_per_shader_stage);
    assert!(total(2) <= limits.max_uniform_buffers_per_shader_stage);
    assert!(total(3) <= limits.max_samplers_per_shader_stage);
    assert!(
        postretro_render_cpu::fluid_surface::reflection::FLUID_PROBE_TABLE_BYTES as u64
            <= limits.max_uniform_buffer_binding_size
    );
    assert!(
        postretro_render_cpu::fluid_surface::reflection::FLUID_PROBE_SUMS_BYTES as u64
            <= limits.max_uniform_buffer_binding_size
    );
}

// The fluid reflection pass owns its layout: camera, world material, its own
// inputs (scene depth, scene colour, its uniform) and the fluid pass's
// parameter window and probe table. It binds no storage buffer, no probe
// colour or distance array and none of the fluid pass's group 5.
#[test]
fn fluid_reflection_pipeline_fragment_bindings_stay_within_limits() {
    let groups = fluid_surface::fluid_reflection_pipeline_bind_group_layout_entries();
    let fragment: Vec<[u32; 4]> = groups
        .iter()
        .map(|entries| stage_inventory(entries, wgpu::ShaderStages::FRAGMENT))
        .collect();
    // (sampled textures, storage buffers, uniform buffers, samplers) per group:
    // 0 camera, 1 world material, 2 the pass's inputs, 3 window and probe table.
    assert_eq!(
        fragment,
        [[0, 0, 1, 0], [4, 0, 1, 1], [2, 0, 1, 0], [0, 0, 2, 0]],
        "fluid reflection FRAGMENT bindings changed"
    );
    let total = |slot: usize| fragment.iter().map(|group| group[slot]).sum::<u32>();
    assert_eq!(
        total(1),
        0,
        "the reflection pass's fragment binds no storage buffer"
    );
    let limits = wgpu::Limits::default();
    assert!(total(0) <= limits.max_sampled_textures_per_shader_stage);
    assert!(total(2) <= limits.max_uniform_buffers_per_shader_stage);
    assert!(total(3) <= limits.max_samplers_per_shader_stage);
}

// Acceptance row 9 (reflection-probe-fluid-pass-performance): the sums pass
// owns a compute layout of 0 the shared camera group, 1 the shared SH group
// and 2 its own (the sums it writes, the share table it reads). Its compute
// stage stays within the downlevel defaults. It widens no shared group: the
// shared entries it reads already carry COMPUTE (SH compose and fog read
// them), and its own entries are COMPUTE-only, so no render stage is charged
// for them. Fluid group 4's sums entry stays FRAGMENT-only.
#[test]
fn reflection_probe_sums_pipeline_compute_bindings_stay_within_limits() {
    use crate::render::reflection_probe_resources::probe_sums_pass_bind_group_layout_entries;
    let groups =
        crate::render::reflection_probe_sums::probe_sums_pipeline_bind_group_layout_entries();
    let compute: Vec<[u32; 4]> = groups
        .iter()
        .map(|entries| stage_inventory(entries, wgpu::ShaderStages::COMPUTE))
        .collect();
    // (sampled textures, storage buffers, uniform buffers, samplers) per group.
    let sh_compute = stage_inventory(
        &crate::render::sh_volume::sh_bind_group_layout_entries(),
        wgpu::ShaderStages::COMPUTE,
    );
    // Group 2 is one pool's sums (written) and table (read), both storage
    // sized to the pool: the world pool's table outgrows a uniform.
    assert_eq!(
        compute,
        [[0, 0, 1, 0], sh_compute, [0, 2, 0, 0]],
        "sums COMPUTE bindings changed"
    );
    let total = |slot: usize| compute.iter().map(|group| group[slot]).sum::<u32>();
    let limits = wgpu::Limits::default();
    assert!(total(0) <= limits.max_sampled_textures_per_shader_stage);
    assert!(
        total(1) <= limits.max_storage_buffers_per_shader_stage,
        "{compute:?}"
    );
    assert!(total(2) <= limits.max_uniform_buffers_per_shader_stage);
    assert!(total(3) <= limits.max_samplers_per_shader_stage);
    assert!(
        postretro_render_cpu::fluid_surface::reflection::FLUID_PROBE_SUMS_BYTES as u64
            <= limits.max_storage_buffer_binding_size
    );
    // The shared entries the sums shader reads (group 0 binding 0, SH
    // bindings 11 and 12) carried COMPUTE before it: nothing was widened.
    let camera = &groups[0][0];
    assert!(camera.visibility.contains(wgpu::ShaderStages::COMPUTE));
    for binding in [
        postretro_render_cpu::sh_volume::BIND_ANIM_DESCRIPTORS,
        postretro_render_cpu::sh_volume::BIND_ANIM_SAMPLES,
    ] {
        let entry = groups[1]
            .iter()
            .find(|entry| entry.binding == binding)
            .expect("SH entry");
        assert_eq!(
            entry.visibility,
            wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE
        );
    }
    for entry in probe_sums_pass_bind_group_layout_entries() {
        assert_eq!(entry.visibility, wgpu::ShaderStages::COMPUTE);
    }
    let group_4 = fluid_surface::fluid_params_bind_group_layout_entries();
    let sums = group_4
        .iter()
        .find(|entry| {
            entry.binding == crate::render::fluid_reflection_probes::FLUID_PROBE_SUMS_BINDING
        })
        .expect("group 4 sums");
    assert_eq!(sums.visibility, wgpu::ShaderStages::FRAGMENT);
}

/// Per-stage binding inventory of one BGL: (sampled textures, storage
/// buffers, uniform buffers, samplers) visible to `stage`.
pub(super) fn stage_inventory(
    entries: &[wgpu::BindGroupLayoutEntry],
    stage: wgpu::ShaderStages,
) -> [u32; 4] {
    let mut counts = [0; 4];
    for entry in entries
        .iter()
        .filter(|entry| entry.visibility.contains(stage))
    {
        let slot = match entry.ty {
            wgpu::BindingType::Texture { .. } => 0,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { .. },
                ..
            } => 1,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                ..
            } => 2,
            wgpu::BindingType::Sampler(_) => 3,
            other => panic!("unexpected forward binding type {other:?}"),
        };
        counts[slot] += 1;
    }
    counts
}

// AC 21 (spatial-residency--lightmap-cell-blocks): the vertex-stage block
// table adds no fragment binding. Derived from the forward pipeline's real
// BGL builders — the same inventory the pipeline layout and device request
// compose — against the per-group snapshot taken before group 6 existed:
// every FRAGMENT count per group is unchanged, and the only VERTEX-visible
// entry beyond that snapshot is the group-6 table.
#[test]
fn forward_bindings_add_only_the_vertex_block_table() {
    use crate::lighting::lightmap::block_table_bind_group_layout_entries;

    for cube in [true, false] {
        let groups = forward_bind_group_layout_entries(cube);
        let fragment: Vec<[u32; 4]> = groups
            .iter()
            .map(|entries| stage_inventory(entries, wgpu::ShaderStages::FRAGMENT))
            .collect();
        // Pre-block-table snapshot of groups 0–5: (sampled, storage, uniform,
        // sampler). Group 5's point-shadow cube is feature-conditional. Group
        // 4's second uniform is the emissive volume table (binding 8): the
        // fragment stage had uniform slots to spare and no sampled-texture or
        // storage slot (emissive-volumes, Delegated answers).
        let group5 = if cube { [4, 0, 1, 1] } else { [3, 0, 1, 1] };
        assert_eq!(
            fragment,
            [
                [0, 0, 1, 0],
                [4, 0, 1, 1],
                [0, 5, 1, 0],
                [3, 3, 1, 1],
                [5, 0, 2, 2],
                group5,
                [0, 0, 0, 0],
            ],
            "forward FRAGMENT bindings changed (cube = {cube})"
        );
        let fragment_uniforms: u32 = fragment.iter().map(|group| group[2]).sum();
        assert_eq!(fragment_uniforms, 7, "six uniforms plus the volume table");
        assert!(fragment_uniforms <= wgpu::Limits::default().max_uniform_buffers_per_shader_stage);
        let table = groups[4]
            .iter()
            .find(|entry| entry.binding == crate::lighting::lightmap::BIND_EMISSIVE_VOLUME_TABLE)
            .expect("group 4 binds the emissive volume table");
        assert_eq!(table.visibility, wgpu::ShaderStages::FRAGMENT);

        let vertex_visible: Vec<(usize, u32)> = groups
            .iter()
            .enumerate()
            .flat_map(|(group, entries)| {
                entries
                    .iter()
                    .filter(|entry| entry.visibility.contains(wgpu::ShaderStages::VERTEX))
                    .map(move |entry| (group, entry.binding))
            })
            .collect();
        let before: Vec<(usize, u32)> = [
            (0, 0),
            (2, 0),
            (2, 1),
            (2, 2),
            (2, 3),
            (2, 4),
            (2, 5),
            (3, 1),
            (3, 2),
            (3, 10),
            (3, 14),
            (3, 15),
            (3, 17),
            // Shared SH depth tiles (id 59), visible where the moments are.
            (3, postretro_render_cpu::sh_volume::BIND_SH_DEPTH_TILES),
        ]
        .to_vec();
        let added: Vec<(usize, u32)> = vertex_visible
            .iter()
            .copied()
            .filter(|entry| !before.contains(entry))
            .collect();
        assert!(
            before.iter().all(|entry| vertex_visible.contains(entry)),
            "a pre-existing VERTEX-visible forward entry disappeared (cube = {cube})"
        );
        assert_eq!(
            added,
            [(LIGHTMAP_BLOCK_TABLE_GROUP as usize, 0)],
            "the block table must be the only VERTEX-visible forward addition"
        );
        assert_eq!(
            groups[LIGHTMAP_BLOCK_TABLE_GROUP as usize],
            block_table_bind_group_layout_entries().to_vec(),
            "group 6 is exactly the block table BGL"
        );
        assert_eq!(
            stage_inventory(
                &groups[LIGHTMAP_BLOCK_TABLE_GROUP as usize],
                wgpu::ShaderStages::VERTEX
            ),
            [0, 1, 0, 0],
            "the block table is one VERTEX storage buffer"
        );
        let vertex_storage: u32 = groups
            .iter()
            .map(|entries| stage_inventory(entries, wgpu::ShaderStages::VERTEX)[1])
            .sum();
        assert!(
            vertex_storage <= 8,
            "forward VERTEX storage buffers ({vertex_storage}) exceed the downlevel limit of 8"
        );
    }
}

#[test]
fn renderer_threads_frame_indirect_scale_into_dynamic_receiver_uploads() {
    let frame = include_str!("../renderer_frame.rs");
    let snapshot = frame
        .find("full.frame_indirect_scale = full.indirect_scale;")
        .expect("each frame must capture the live renderer scale");
    let upload = frame
        .find("indirect_scale: full.frame_indirect_scale,")
        .expect("world/fluid group 0 must use that frame snapshot");
    assert!(snapshot < upload, "capture scale before uploading group 0");
    for (receiver, source) in [
        ("mesh_pass", include_str!("../renderer_render_frame.rs")),
        (
            "kinematic_brush",
            include_str!("../renderer_dynamic_frame.rs"),
        ),
    ] {
        let anchor = format!("{receiver}.write_light_params(");
        let args = source
            .split(&anchor)
            .nth(1)
            .expect("receiver must upload params during rendering")
            .split_once(");")
            .expect("params upload call must terminate")
            .0;
        assert!(
            args.contains("full.frame_indirect_scale,"),
            "{receiver} must upload the renderer scale captured with world/fluid group 0",
        );
        assert!(!args.contains("full.indirect_scale,"));
    }
}
