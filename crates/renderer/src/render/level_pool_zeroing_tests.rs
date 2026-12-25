// A new level's light pools are zeroed by its build on the upload thread, so the first frame to bind them clears nothing: which layers and buffers the build zeroed, since wgpu's own record of what it still owes a clear is private.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::sync::Arc;

use glam::Vec3;
use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_level_format::sh_volume::AnimationDescriptor;
use postretro_level_loader::GpuLightingPayloads;
use postretro_render_cpu::sh_residency::plan_sh_residency;
use postretro_render_cpu::texture_prep::prepare_world_textures;
use postretro_render_cpu::uv_normalize::{diffuse_dims, normalize_world_uvs_with_dims};
use postretro_render_data::material::TextureMaterial;

use super::billboard_direct_scatter::tests::{animated_scatter_fixture, scatter_base_fixture};
use super::direct_sh_promotion_split_test::{animated_delta, static_delta};
use super::fluid_baked_frame_test_fixtures::{direct_section, sh_section};
use super::level_build::tests::{build_fluid, no_extras, publish_retire, rest, take, tiers_now};
use super::level_build::{GeometryRest, GeometrySource};
use super::level_resource_set_tests::spot_light;
use super::lightmap_residency_test::one_block_per_page;
use super::renderer_textures::tests::with_one_triangle;
use super::*;
use crate::lighting::lightmap::test_fixtures::{block_fixture, zero_texels};
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::upload_thread::tests::wait_for;
pub(crate) use crate::render::upload_writes::Zeroed;

/// Everything `thread` zeroed since the last call.
pub(crate) fn take_zeroed(thread: &UploadThread) -> Vec<Zeroed> {
    wait_for(thread.submit(|context: &UploadContext| Ok(context.writes.take_zeroed())))
        .expect("the log reads")
}

/// Every layer of every mip of `texture` is in `zeroed`.
pub(crate) fn assert_layers_zeroed(zeroed: &[Zeroed], texture: &wgpu::Texture) {
    let layers = match texture.dimension() {
        wgpu::TextureDimension::D3 => 1,
        _ => texture.depth_or_array_layers(),
    };
    for layer in 0..layers {
        for mip in 0..texture.mip_level_count() {
            let texture = texture.clone();
            let zeroed_layer = Zeroed::Layer {
                texture,
                mip,
                layer,
            };
            assert!(zeroed.contains(&zeroed_layer), "{zeroed_layer:?}");
        }
    }
}

/// Every byte of `buffer` is in `zeroed`, in however many ranges.
pub(crate) fn assert_buffer_zeroed(zeroed: &[Zeroed], buffer: &wgpu::Buffer) {
    let mut ranges: Vec<_> = zeroed
        .iter()
        .filter_map(|item| match item {
            Zeroed::Buffer {
                buffer: zeroed,
                range,
            } if zeroed == buffer => Some((range.start, range.end)),
            _ => None,
        })
        .collect();
    ranges.sort_unstable();
    let covered = ranges.iter().fold(0, |covered, &(start, end)| {
        if start <= covered {
            covered.max(end)
        } else {
            covered
        }
    });
    assert_eq!(covered, buffer.size(), "{buffer:?} zeroed in {ranges:?}");
}

#[test]
fn a_streamed_sh_level_arrives_with_every_pool_zeroed_on_the_upload_thread() {
    let test = "a_streamed_sh_level_arrives_with_every_pool_zeroed_on_the_upload_thread";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (_temp, path) = sh_streaming::write_nine_cluster_prl();
    let root = tempfile::tempdir().unwrap();
    let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
    let prepared = prepare_world_textures(
        &world.texture_names,
        &world.texture_cache_keys,
        root.path(),
        &materials,
    );
    normalize_world_uvs_with_dims(&mut world, &diffuse_dims(&prepared));
    let sh_plan = world.sh_stream_manifest().map(|manifest| {
        plan_sh_residency(manifest, &world.cells, world.baked_max_lead()).expect("the plan accepts")
    });
    let gpu_lighting_payloads = world.take_gpu_lighting_payloads();
    let world = Arc::new(world);
    let _ = take_zeroed(&renderer.full().upload_thread);

    let (builder, mut pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
    builder.textures(prepared, materials.clone());
    builder.geometry_from(
        Box::new(move |visit| visit(&level_world_to_geometry(&world, &materials), no_extras())),
        GeometryRest {
            gpu_lighting_payloads,
            sh_plan,
            lightmap_plan: None,
            fluid: None,
            planar_candidate: None,
        },
    );
    builder.finish();
    let id = take(&mut renderer, &mut pending).expect("the streamed build succeeds");
    let zeroed = take_zeroed(&renderer.full().upload_thread);
    publish_retire(&mut renderer, id);

    let streaming = renderer.level().sh_streaming.as_ref();
    let (textures, buffers) = streaming.expect("the set streams").unwritten_at_creation();
    assert!(
        textures.len() >= 3 && buffers.len() >= 4,
        "the fixture has pools"
    );
    for texture in &textures {
        assert_layers_zeroed(&zeroed, texture);
    }
    for buffer in &buffers {
        assert_buffer_zeroed(&zeroed, buffer);
    }
}

#[test]
fn a_probe_pool_arrives_zeroed_on_the_upload_thread() {
    let test = "a_probe_pool_arrives_zeroed_on_the_upload_thread";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let _ = take_zeroed(&renderer.full().upload_thread);
    let tiers = tiers_now(&renderer);
    let id = build_fluid(&mut renderer, tiers);
    let zeroed = take_zeroed(&renderer.full().upload_thread);
    publish_retire(&mut renderer, id);

    let probes = renderer.reflection_probes().expect("the set has probes");
    let pool = probes.class(ReflectionProbeClass::Water);
    for array in pool.arrays() {
        assert_layers_zeroed(&zeroed, array);
    }
    let [_, sums, map] = pool.buffers();
    assert_buffer_zeroed(&zeroed, sums);
    assert_buffer_zeroed(&zeroed, map);
}

/// An all-resident level with every section its compose passes and its
/// lightmap pools read: ids 34, 35, 41, 45, 47, 48, and a lit animated page
/// over one static block.
fn whole_load_source() -> GeometrySource {
    let mut sh = sh_section([-1.0; 3], [1.0; 3], [2, 2, 2], |_| Vec3::splat(0.25));
    sh.animation_descriptors = vec![AnimationDescriptor {
        period: 1.0,
        base_color: [1.0; 3],
        start_active: 1,
        ..Default::default()
    }];
    let direct = direct_section(&sh, Vec3::splat(0.5));
    let blocks = block_fixture(&[(64, 64)], 2, &zero_texels());
    let (weight_maps, chunks) = one_block_per_page(1);
    Box::new(move |visit| {
        with_one_triangle(
            &[TextureMaterial::DEFAULT],
            Some(&sh),
            Some(&direct),
            &[spot_light()],
            |geometry| {
                let geometry = LevelGeometry {
                    sh_storage: LevelGeometryShStorage::Legacy,
                    lightmap: Some(&blocks.index),
                    shadowmask_atlas: blocks.shadowmask.as_ref(),
                    animated_light_weight_maps: Some(&weight_maps),
                    animated_light_chunks: Some(&chunks),
                    direct_sh_delta_volumes: Some(&static_delta()),
                    animated_direct_sh_delta_volumes: Some(&animated_delta()),
                    billboard_direct_scatter_volume: Some(&scatter_base_fixture()),
                    animated_billboard_direct_scatter_delta_volumes: Some(
                        &animated_scatter_fixture(),
                    ),
                    entity_shadow_lights: &[0],
                    ..*geometry
                };
                visit(&geometry, no_extras())
            },
        )
    })
}

#[test]
fn a_whole_load_level_arrives_with_its_pools_and_composed_atlases_zeroed() {
    let test = "a_whole_load_level_arrives_with_its_pools_and_composed_atlases_zeroed";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let _ = take_zeroed(&renderer.full().upload_thread);
    let (builder, mut pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
    let blocks = block_fixture(&[(64, 64)], 2, &zero_texels());
    let rest = GeometryRest {
        gpu_lighting_payloads: GpuLightingPayloads {
            blocks: blocks.payloads,
        },
        ..rest()
    };
    builder.geometry_from(whole_load_source(), rest);
    builder.finish();
    let id = take(&mut renderer, &mut pending).expect("the whole-load build succeeds");
    let zeroed = take_zeroed(&renderer.full().upload_thread);
    publish_retire(&mut renderer, id);

    let level = renderer.level();
    let sh = &level.sh_volume_resources;
    assert_layers_zeroed(&zeroed, &sh.total_atlas_texture);
    let direct = sh.direct.composed_textures();
    assert_eq!(direct.len(), 3, "composed, handoff and intermediate");
    let scatter = sh.billboard_direct_scatter.composed_texture();
    let pool = level.lightmap_resources.held_textures();
    assert_eq!(pool.len(), 3, "irradiance, direction and the mask");
    let animated: Vec<_> = level.animated_lightmap.atlases().collect();
    assert_eq!(animated.len(), 2, "irradiance and direction");
    for texture in direct
        .iter()
        .chain([scatter.expect("the scatter composes")])
        .chain(pool)
        .chain(animated)
    {
        assert_layers_zeroed(&zeroed, texture);
    }
}
