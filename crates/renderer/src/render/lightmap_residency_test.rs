// GPU coverage of the lightmap-family byte meter: the rows describe the
// textures actually bound — a real compact atlas, the placeholder that
// replaced a rejected one — and with no level set active the meter is empty.
// See: context/lib/rendering_pipeline.md §7.8
//
// Intentional exception to testing_guide.md §3 "No GPU context in tests": the
// meter reads wgpu textures. The self-skipping tests set
// `POSTRETRO_REQUIRE_GPU` like `animated_atlas_parity_test`; the whole-renderer
// test is on-demand, like the other offscreen-renderer coverage.

use crate::render::GpuDevice;
use postretro_level_format::animated_light_chunks::{
    AnimatedLightChunk, AnimatedLightChunksSection,
};
use postretro_level_format::animated_light_weight_maps::{
    AnimatedBlock, AnimatedLightWeightMapsSection, ChunkAtlasRect, TexelLight, TexelLightEntry,
};
use postretro_level_format::animated_lightmap_atlas::ANIMATED_BLOCK_TABLE_UNIFORM_BYTES;
use postretro_level_format::level_load_cost::{
    LevelLoad, LightmapLoad, LoadTerm, price_level_load,
};
use postretro_level_format::lightmap::{
    IRRADIANCE_FORMAT_BC6H, LightmapBlock, LightmapBlockIndex, LightmapSection,
};
use postretro_render_cpu::sh_volume::ANIMATION_DESCRIPTOR_SIZE;

use super::animated_lightmap::{
    AnimatedLightmapResources, AnimatedLmDebugConfig, with_dummy_fallback,
};
use super::gpu_test_harness::live_label_bytes;
use super::level_load_price_tests::no_assets;
use super::pipeline_layout::uniform_bind_group_layout_entries;
use super::residency::ResidencyAllocationState;
use super::sh_volume::AnimatedLightBuffers;
use super::{LIGHTMAP_ANIMATED_DIRECTION, LIGHTMAP_ANIMATED_IRRADIANCE};

fn device_or_skip(test: &str) -> Option<GpuDevice> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let device = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()
    .and_then(|adapter| {
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("lightmap_residency_test Device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .ok()
    })
    .map(|(device, _queue)| GpuDevice::new(device));
    if device.is_none() {
        let required = std::env::var("POSTRETRO_REQUIRE_GPU")
            .is_ok_and(|value| !value.is_empty() && value != "0");
        assert!(
            !required,
            "{test}: POSTRETRO_REQUIRE_GPU is set but no GPU adapter is available"
        );
        eprintln!("[lightmap_residency_test] skipping {test}: no GPU adapter available");
    }
    device
}

/// `pages` 8×8 blocks on as many 64² pages, each with one lit 1×1 chunk.
pub(super) fn one_block_per_page(
    pages: u32,
) -> (AnimatedLightWeightMapsSection, AnimatedLightChunksSection) {
    let section = AnimatedLightWeightMapsSection {
        page_size: 64,
        compact_layers: pages,
        blocks: (0..pages)
            .map(|page| AnimatedBlock {
                lightmap_block: 0,
                block_x: 0,
                block_y: 0,
                compact_x: 0,
                compact_y: 0,
                compact_layer: page,
                width: 8,
                height: 8,
            })
            .collect(),
        chunk_rects: (0..pages)
            .map(|page| ChunkAtlasRect {
                compact_x: 2,
                compact_y: 2,
                width: 1,
                height: 1,
                texel_offset: page,
                block: page,
            })
            .collect(),
        offset_counts: (0..pages)
            .map(|_| TexelLightEntry {
                offset: 0,
                count: 1,
            })
            .collect(),
        texel_lights: vec![TexelLight {
            light_index: 0,
            weight: 1.0,
            direction_oct: [0, 0],
        }],
    };
    let chunks = AnimatedLightChunksSection {
        chunks: (0..pages)
            .map(|_| AnimatedLightChunk {
                aabb_min: [0.0; 3],
                face_index: 0,
                aabb_max: [1.0; 3],
                index_offset: 0,
                uv_min: [0.0; 2],
                uv_max: [1.0; 2],
                index_count: 0,
                _padding: 0,
            })
            .collect(),
        light_indices: Vec::new(),
    };
    (section, chunks)
}

/// Build the animated pair the way level install does: the constructor, and
/// on failure the dummy marked as a fallback.
fn install_animated(
    device: &GpuDevice,
    section: &AnimatedLightWeightMapsSection,
    chunks: &AnimatedLightChunksSection,
    static_blocks: &[(u32, u32)],
) -> (Result<(), String>, AnimatedLightmapResources) {
    let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("meter uniforms layout"),
        entries: &uniform_bind_group_layout_entries(),
    });
    let animation = AnimatedLightBuffers::for_test(device, vec![0u8; ANIMATION_DESCRIPTOR_SIZE]);
    let built = AnimatedLightmapResources::new(
        device,
        Some(section),
        Some(chunks),
        &[],
        &animation,
        &super::animated_lightmap::AnimatedLightmapPipelines::new(device, &uniform_layout),
        Some(static_blocks),
        AnimatedLmDebugConfig::disabled(),
    );
    let outcome = built.as_ref().map(|_| ()).map_err(Clone::clone);
    let resources = with_dummy_fallback(
        built,
        || {
            AnimatedLightmapResources::dummy(device, &animation, AnimatedLmDebugConfig::disabled())
                .into_fallback()
        },
        "animated lightmap meter test",
    );
    (outcome, resources)
}

#[test]
fn a_real_compact_atlas_meters_page_count_times_page_bytes() {
    let Some(device) = device_or_skip("a_real_compact_atlas_meters_page_count_times_page_bytes")
    else {
        return;
    };
    let (section, chunks) = one_block_per_page(3);
    let (outcome, resources) = install_animated(&device, &section, &chunks, &[(64, 64)]);
    assert_eq!(outcome, Ok(()));
    let [irradiance, direction] = resources.residency_rows();
    assert_eq!(irradiance.name, LIGHTMAP_ANIMATED_IRRADIANCE);
    assert_eq!(direction.name, LIGHTMAP_ANIMATED_DIRECTION);
    assert_eq!(irradiance.bytes, 3 * 64 * 64 * 8, "Rgba16Float pages");
    assert_eq!(direction.bytes, 3 * 64 * 64 * 4, "Rgba8Unorm pages");
    assert_eq!(irradiance.state, ResidencyAllocationState::Data);
}

// Eight-texel blocks of one-texel chunks, so each chunk is one workgroup.
#[test]
fn an_animated_lightmap_allocates_what_its_load_is_priced_at() {
    let Some(device) = device_or_skip("an_animated_lightmap_allocates_what_its_load_is_priced_at")
    else {
        return;
    };
    let (section, chunks) = one_block_per_page(3);
    let (outcome, resources) = install_animated(&device, &section, &chunks, &[(64, 64)]);
    assert_eq!(outcome, Ok(()));
    let lightmap = static_block(64);
    let price = price_level_load(
        &LevelLoad {
            lightmap: Some(LightmapLoad {
                lightmap: &lightmap,
                shadowmask: None,
                streamed: true,
            }),
            animated_lightmap: Some(&section),
            ..LevelLoad::default()
        },
        &mut no_assets(),
    );
    assert_eq!(
        live_label_bytes(
            &device,
            None,
            &[
                "Animated LM Atlas",
                "Animated LM Direction Atlas",
                "Animated LM Chunk Rects",
                "Animated LM Offset Counts",
                "Animated LM Texel Lights",
                "Animated LM Dispatch Tiles",
            ]
        ),
        price.bytes(LoadTerm::AnimatedLightmap) - u64::from(ANIMATED_BLOCK_TABLE_UNIFORM_BYTES),
        "all but the block table, which the static lightmap's resources hold"
    );
    drop(resources);
}

/// Id 22's index of one square block.
fn static_block(edge: u16) -> LightmapBlockIndex {
    LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        mode: Default::default(),
        blocks: vec![LightmapBlock {
            cell_id: 0,
            width: edge,
            height: edge,
            codec: Default::default(),
            irradiance: Vec::new(),
            direction: Vec::new(),
        }],
    }
    .index()
}

/// Pin P7: an atlas rejected after its size is known (here, more pages than
/// the device's array-layer limit) meters the placeholder that replaced it.
#[test]
fn a_rejected_atlas_meters_its_placeholder_not_the_rejected_size() {
    let Some(device) =
        device_or_skip("a_rejected_atlas_meters_its_placeholder_not_the_rejected_size")
    else {
        return;
    };
    let pages = device.limits().max_texture_array_layers + 1;
    let (section, chunks) = one_block_per_page(pages);
    let (outcome, resources) = install_animated(&device, &section, &chunks, &[(64, 64)]);
    let error = outcome.expect_err("more pages than the device allows must be rejected");
    assert!(error.contains("maxTextureArrayLayers"), "{error}");
    let [irradiance, direction] = resources.residency_rows();
    assert_eq!(irradiance.bytes, 8, "1×1 Rgba16Float placeholder");
    assert_eq!(direction.bytes, 4, "1×1 Rgba8Unorm placeholder");
    assert_eq!(irradiance.state, ResidencyAllocationState::Fallback);
    assert_eq!(direction.state, ResidencyAllocationState::Fallback);
}

/// Pins P5 and P12 through the renderer's own install and unload wiring: a
/// level without animated lights meters the animated pair at placeholder
/// size, with no set active (at boot and after an unload) the meter is empty,
/// and the next level's rows are its own.
#[test]
#[ignore = "on-demand GPU coverage"]
fn offscreen_renderer_meter_is_empty_with_no_active_set() {
    use crate::lighting::lightmap::test_fixtures::{block_fixture, zero_texels};
    use crate::render::Renderer;
    use postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;

    let mut renderer = match Renderer::new_offscreen(8, 8) {
        Ok(renderer) => renderer,
        Err(error) if error.to_string().contains("requires a GPU adapter") => return,
        Err(error) => panic!("offscreen renderer must initialize: {error:#}"),
    };
    let boot = renderer
        .lightmap_residency_report()
        .cloned()
        .expect("a full renderer reports with no level set");
    assert_eq!(
        boot,
        super::LightmapResidencyReport::EMPTY,
        "no set active: nothing lightmap-family is bound"
    );

    // Five 1024² Rgba16Float cell blocks fill two pool layers; no animated
    // sections.
    let level_a_blocks = block_fixture(&[(1024, 1024); 5], 2, &zero_texels());
    let layer_bytes = u64::from(LIGHTMAP_POOL_LAYER_EDGE * LIGHTMAP_POOL_LAYER_EDGE * 8);
    let install = |renderer: &mut Renderer,
                   index: Option<&postretro_level_format::lightmap::LightmapBlockIndex>,
                   payloads| {
        let empty_bvh = crate::render::BvhTree {
            nodes: Vec::new(),
            leaves: Vec::new(),
            root_node_index: 0,
        };
        let geometry = crate::render::LevelGeometry {
            vertices: &[],
            vertex_spec_owners: &[],
            vertex_emissive_volumes: &[],
            reflection_probes: None,
            emissive_volumes: &[],
            area_glow_lights: &[],
            indices: &[],
            bvh: &empty_bvh,
            lights: &[],
            light_influences: &[],
            sh_volume: None,
            sh_storage: crate::render::LevelGeometryShStorage::Legacy,
            probe_depth_tiles: None,
            lightmap: index,
            lightmap_streaming: None,
            chunk_light_list: None,
            animated_light_chunks: None,
            animated_light_weight_maps: None,
            delta_sh_volumes: None,
            direct_sh_volume: None,
            direct_sh_delta_volumes: None,
            animated_direct_sh_delta_volumes: None,
            billboard_direct_scatter_volume: None,
            animated_billboard_direct_scatter_delta_volumes: None,
            mover_probe_channel: None,
            entity_shadow_lights: &[],
            shadowmask_atlas: None,
            sdf_atlas: None,
            lightmap_mode: postretro_level_loader::LightmapMode::default(),
            cell_draw_index: None,
            kinematic_geometry: None,
            cells: &[],
            texture_materials: &[],
            texture_surfaces: &[],
            sky: None,
        };
        renderer
            .install_level_geometry(&geometry, payloads)
            .expect("level resources install");
    };

    install(
        &mut renderer,
        Some(&level_a_blocks.index),
        postretro_level_loader::GpuLightingPayloads {
            blocks: level_a_blocks.payloads.clone(),
        },
    );
    let level_a = renderer.lightmap_residency_report().cloned().unwrap();
    assert_eq!(
        level_a.bytes(super::LIGHTMAP_STATIC_IRRADIANCE),
        Some(2 * layer_bytes),
        "the pool meters its layers, not the block bytes"
    );
    assert_eq!(level_a.allocations.len(), 5, "one row per family texture");
    for (name, placeholder_bytes) in [
        (LIGHTMAP_ANIMATED_IRRADIANCE, 8),
        (LIGHTMAP_ANIMATED_DIRECTION, 4),
    ] {
        assert_eq!(
            level_a.bytes(name),
            Some(placeholder_bytes),
            "no animated lights: {name} meters its 1×1 placeholder"
        );
    }

    renderer.release_level_resources();
    assert_eq!(
        renderer.lightmap_residency_report().cloned().unwrap(),
        super::LightmapResidencyReport::EMPTY,
        "after an unload no set is active and the meter is empty"
    );

    // Level B: one small block on one pool layer; its rows are its own.
    let level_b_blocks = block_fixture(&[(64, 64)], 2, &zero_texels());
    install(
        &mut renderer,
        Some(&level_b_blocks.index),
        postretro_level_loader::GpuLightingPayloads {
            blocks: level_b_blocks.payloads.clone(),
        },
    );
    let level_b = renderer.lightmap_residency_report().cloned().unwrap();
    assert_eq!(
        level_b.bytes(super::LIGHTMAP_STATIC_IRRADIANCE),
        Some(layer_bytes)
    );
}
