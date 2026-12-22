// A new level's light pools are zeroed by its build on the upload thread, so the first frame to bind them clears nothing: which layers and buffers the build zeroed, since wgpu's own record of what it still owes a clear is private.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::sync::Arc;

use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_render_cpu::sh_residency::plan_sh_residency;
use postretro_render_cpu::texture_prep::prepare_world_textures;
use postretro_render_cpu::uv_normalize::{diffuse_dims, normalize_world_uvs_with_dims};
use postretro_render_data::material::TextureMaterial;

use super::level_build::GeometryRest;
use super::level_build::tests::{build_fluid, no_extras, publish_retire, take, tiers_now};
use super::*;
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::upload_thread::tests::wait_for;
use crate::render::upload_writes::Zeroed;

/// Everything `renderer`'s upload thread zeroed since the last call.
fn take_zeroed(renderer: &Renderer) -> Vec<Zeroed> {
    let thread = &renderer.full().upload_thread;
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

fn assert_buffer_zeroed(zeroed: &[Zeroed], buffer: &wgpu::Buffer) {
    let whole = Zeroed::Buffer {
        buffer: buffer.clone(),
        range: 0..buffer.size(),
    };
    assert!(zeroed.contains(&whole), "{whole:?}");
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
    let prepared =
        prepare_world_textures(&world.texture_names, &world.texture_cache_keys, root.path());
    normalize_world_uvs_with_dims(&mut world, &diffuse_dims(&prepared));
    let sh_plan = world.sh_stream_manifest().map(|manifest| {
        plan_sh_residency(manifest, &world.cells, world.baked_max_lead()).expect("the plan accepts")
    });
    let gpu_lighting_payloads = world.take_gpu_lighting_payloads();
    let world = Arc::new(world);
    let _ = take_zeroed(&renderer);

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
    let zeroed = take_zeroed(&renderer);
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
    let _ = take_zeroed(&renderer);
    let tiers = tiers_now(&renderer);
    let id = build_fluid(&mut renderer, tiers);
    let zeroed = take_zeroed(&renderer);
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
