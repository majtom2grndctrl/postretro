//! Actual renderer entry-point proofs for the deferred upload contract.
//! See: context/plans/done/per-frame-upload-batching/index.md

use super::UploadCounts;
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::{
    ClearColor, FirstPersonPass, FrameScene, GpuDevice, Renderer, ShSampleRegionSets,
};
use glam::{Mat4, Vec3};
use postretro_level_loader::ShDrainBatch;
use postretro_visibility::{CameraCullVisibility, VisibilityPath, VisibleCells};

const CLEAR: ClearColor = ClearColor {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};
const ALL: VisibleCells = VisibleCells::DrawAll;
fn camera() -> CameraCullVisibility<'static> {
    CameraCullVisibility {
        cells: &ALL,
        path: VisibilityPath::EmptyWorldFallback,
    }
}
fn regions() -> ShSampleRegionSets<'static> {
    ShSampleRegionSets {
        visible_cells: &ALL,
        fog_cells: &[],
        movers: &[],
    }
}
fn renderer() -> Option<Renderer> {
    let mut renderer = offscreen_renderer_or_skip("renderer uploads", 64, 64)?;
    // Level writers need a level: the empty one, no geometry or lights.
    renderer.install_empty_level_for_test();
    Some(renderer)
}
fn assert_submit(renderer: &Renderer, before: UploadCounts, submits: u64) {
    let after = renderer.queue.counts();
    assert!(
        after.writes > before.writes,
        "actual renderer writers must stage"
    );
    assert_eq!(after.direct_writes, before.direct_writes);
    assert_eq!(after.submits - before.submits, submits);
    assert_eq!(after.batches - before.batches, 1);
    assert_eq!(after.batches_first - before.batches_first, 1);
    renderer
        .queue
        .assert_empty("renderer integration frame exit");
}
fn site_writes(renderer: &Renderer, file: &str, source: &str, needle: &str) -> u64 {
    let line = source
        .lines()
        .position(|line| line.contains(needle))
        .expect("writer anchor") as u32
        + 1;
    renderer
        .queue
        .writer_counts()
        .iter()
        .filter(|writer| writer.is_at(file, line))
        .map(|writer| writer.writes)
        .sum()
}

/// Compute reads the real UNIFORM buffer, avoiding production COPY_SRC flags.
struct Probe {
    readback: wgpu::Buffer,
}
impl Probe {
    fn record(
        renderer: &Renderer,
        encoder: &mut wgpu::CommandEncoder,
        buffer: &wgpu::Buffer,
        source: &'static str,
        size: u64,
    ) -> Self {
        let device = &renderer.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("renderer uniform readback proof"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("renderer uniform readback proof"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniform probe output"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniform probe readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: std::num::NonZeroU64::new(size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
        Self { readback }
    }
    fn read(self, renderer: &Renderer) -> Vec<u8> {
        let (send, recv) = std::sync::mpsc::channel();
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                send.send(result).unwrap();
            });
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        recv.recv().unwrap().unwrap();
        let bytes = self
            .readback
            .slice(..)
            .get_mapped_range()
            .expect("buffer mapped for readback")
            .to_vec();
        self.readback.unmap();
        bytes
    }
}
fn read_frame_uniforms(renderer: &Renderer) -> Vec<u8> {
    renderer
        .queue
        .assert_empty("capture uniform proof readback");
    let before = renderer.queue.counts();
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    let probe = Probe::record(
        renderer,
        &mut encoder,
        &renderer.full().uniform_buffer,
        include_str!("frame_readback.wgsl"),
        128,
    );
    renderer
        .queue
        .submit_unbatched([encoder.finish()], "capture uniform proof readback");
    assert_eq!(renderer.queue.counts().batches, before.batches);
    probe.read(renderer)
}
fn record_window(
    renderer: &mut Renderer,
    font: &mut postretro_ui::text::FontSystem,
) -> wgpu::CommandEncoder {
    let output = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("headless window branch"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.surface_config.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = output.create_view(&Default::default());
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    renderer
        .record_scene_passes(
            &mut encoder,
            Some(font),
            Some(&view),
            camera(),
            &[],
            &[],
            &[],
            regions(),
            None,
            Mat4::IDENTITY,
            &[],
            &[],
            1.0,
            CLEAR,
            FrameScene::World(&Default::default()),
            FirstPersonPass::Record,
        )
        .unwrap();
    encoder
}

#[test]
fn mesh_light_params_stage_once_for_world_viewmodel_both_and_neither() {
    use postretro_render_cpu::mesh_instances::{MeshInstanceInput, MeshPaletteCacheKey};
    let Some(mut renderer) = renderer() else {
        return;
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    let model = "models/pose-modifier-fixture/joint_zones.gltf";
    assert!(
        renderer
            .load_skinned_model(model, &root, &root.join("cache"))
            .is_some()
    );
    let mut font = postretro_ui::text::build_font_system();
    for (world, viewmodel) in [(true, false), (false, true), (true, true), (false, false)] {
        let draws: Vec<_> = [(false, world), (true, viewmodel)]
            .into_iter()
            .filter(|(_, enabled)| *enabled)
            .map(|(is_viewmodel, _)| MeshInstanceInput {
                model: postretro_model::ModelHandle::from(model),
                transform: Mat4::IDENTITY,
                shadow_bias_scale: 1.0,
                fade_owner: postretro_model::fade_store::FadeOwner::Entity(u32::from(is_viewmodel)),
                palette_cache_key: MeshPaletteCacheKey::Entity(u32::from(is_viewmodel)),
                sample: postretro_model::sample_params::MeshSampleParams::rest(),
                pose_inputs: None,
                resample: true,
                forward_visible: true,
                dynamic_shadow_visible: false,
                mirror: postretro_render_cpu::mesh_instances::MirrorReach::Hidden,
                glow: None,
                presentation: if is_viewmodel {
                    postretro_render_cpu::mesh_instances::MeshPresentation::Viewmodel
                } else {
                    postretro_render_cpu::mesh_instances::MeshPresentation::World
                },
            })
            .collect();
        renderer.set_mesh_draws(&draws);
        let source = include_str!("../mesh_pass/lighting.rs");
        let count = site_writes(
            &renderer,
            "mesh_pass/lighting.rs",
            source,
            "queue.write_buffer(&self.light_params_buffer",
        );
        let before = renderer.queue.counts();
        renderer.update_per_frame_uniforms(Mat4::IDENTITY, Vec3::ZERO, 1.0);
        renderer.update_viewmodel_view_projection(1.0, Mat4::IDENTITY);
        let encoder = record_window(&mut renderer, &mut font);
        renderer.submit_windowed_frame(encoder);
        assert_submit(&renderer, before, 1);
        assert_eq!(
            site_writes(
                &renderer,
                "mesh_pass/lighting.rs",
                source,
                "queue.write_buffer(&self.light_params_buffer"
            ) - count,
            u64::from(world || viewmodel),
            "world={world}, viewmodel={viewmodel}"
        );
    }
    eprintln!("[UploadProof] mesh light params: 4 adapter cases ran");
}

/// GPU proof for the ghost pass (rendering_pipeline.md §7.9): both
/// `render.ghosts` pipelines build with the full renderer, and a frame holding a
/// world mesh and two ghosts of it records and submits under each mode with no
/// validation error.
#[test]
fn ghost_draws_record_through_blend_and_dither_pipelines() {
    use postretro_render_cpu::ghost_instance::GhostInstanceLook;
    use postretro_render_cpu::ghost_transparency::GhostTransparency;
    use postretro_render_cpu::mesh_instances::{
        MeshInstanceInput, MeshPaletteCacheKey, MeshPresentation,
    };
    let Some(mut renderer) = renderer() else {
        return;
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    let model = "models/pose-modifier-fixture/joint_zones.gltf";
    assert!(
        renderer
            .load_skinned_model(model, &root, &root.join("cache"))
            .is_some()
    );
    let real = MeshInstanceInput {
        model: postretro_model::ModelHandle::from(model),
        transform: Mat4::IDENTITY,
        shadow_bias_scale: 1.0,
        fade_owner: postretro_model::fade_store::FadeOwner::Entity(1),
        palette_cache_key: MeshPaletteCacheKey::Entity(1),
        sample: postretro_model::sample_params::MeshSampleParams::rest(),
        pose_inputs: None,
        resample: true,
        forward_visible: true,
        dynamic_shadow_visible: true,
        mirror: postretro_render_cpu::mesh_instances::MirrorReach::Hidden,
        glow: None,
        presentation: MeshPresentation::World,
    };
    let ghosts: Vec<_> = [0u16, 1]
        .map(|link| MeshInstanceInput {
            transform: Mat4::from_translation(Vec3::new(f32::from(link) + 1.0, 0.0, 0.0)),
            palette_cache_key: real.palette_cache_key.ghost_through(link),
            dynamic_shadow_visible: false,
            mirror: postretro_render_cpu::mesh_instances::MirrorReach::Hidden,
            presentation: MeshPresentation::Ghost(GhostInstanceLook {
                opacity: 0.5,
                saturation: 0.0,
                tint: [1.0, 0.8, 0.6],
            }),
            ..real.clone()
        })
        .into();
    let mut font = postretro_ui::text::build_font_system();
    for mode in GhostTransparency::ALL {
        renderer.set_ghost_transparency(mode);
        renderer.set_mesh_draws(std::slice::from_ref(&real));
        renderer.set_ghost_mesh_draws(&ghosts);
        let before = renderer.queue.counts();
        renderer.update_per_frame_uniforms(Mat4::IDENTITY, Vec3::ZERO, 1.0);
        let encoder = record_window(&mut renderer, &mut font);
        renderer.submit_windowed_frame(encoder);
        assert_submit(&renderer, before, 1);
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
    }
    eprintln!("[UploadProof] ghost pass: blend and dither frames ran");
}

/// GPU proof for the mover and billboard ghost passes (rendering_pipeline.md
/// §7.9): both mover ghost pipelines and the billboard ghost pipeline build
/// with the full renderer, and a frame holding a real mover, two ghosts of it
/// (one mover id, two links) and a projectile billboard ghost records and
/// submits under each `render.ghosts` mode with no validation error.
#[test]
fn mover_and_billboard_ghosts_record_through_their_pipelines_in_both_modes() {
    use postretro_level_format::geometry::Vertex;
    use postretro_render_cpu::ghost_instance::{
        GhostInstanceLook, KinematicGhostInstance, pack_ghost_sprite_instance,
    };
    use postretro_render_cpu::ghost_transparency::GhostTransparency;
    let Some(mut renderer) = renderer() else {
        return;
    };
    let vertex = |position: [f32; 3]| {
        Vertex::new(
            position,
            [0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            true,
            [0.0, 0.0],
            0,
        )
    };
    let mover = postretro_level_loader::LoadedKinematicMover {
        mover_id: 3,
        name: "barrier".into(),
        tags: vec!["barrier".into()],
        origin: Vec3::ZERO,
        nodes: Vec::new(),
        speed_mps: 1.0,
        wait_ms: 0.0,
        move_mode: 1,
        start_on_spawn: false,
        vertices: vec![
            vertex([-0.5, -0.5, -2.0]),
            vertex([0.5, -0.5, -2.0]),
            vertex([0.0, 0.5, -2.0]),
        ],
        indices: vec![0, 1, 2],
        face_meta: Vec::new(),
        spin_axis: Vec3::ZERO,
        spin_speed_deg_s: 0.0,
        spin_accel_deg_s2: 0.0,
        carry_yaw: false,
        block_policy: "displace".into(),
        crush_damage: 0.0,
        crush_interval_ms: 0.0,
        auto_close_ms: None,
        open_event: None,
        close_event: None,
        blocked_event: None,
        crush_event: None,
        open_sound: None,
        close_sound: None,
        blocked_sound: None,
        crush_sound: None,
        sealed_portal_ids: Vec::new(),
        carried_lights: Vec::new(),
        crush_damage_type: None,
        light_ramp: Default::default(),
    };
    let geometry = postretro_level_loader::KinematicGeometry {
        movers: vec![mover],
    };
    let device = renderer.device.clone();
    renderer
        .level_mut()
        .kinematic
        .replace_geometry(&device, &geometry, 1);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    renderer.register_smoke_collection(
        "ghost-proof",
        "smoke_puff",
        &[root.join("textures")],
        &root.join("cache"),
        crate::render::SpriteCollectionRegistration {
            spec_intensity: 0.0,
            spec_exponent: 16.0,
        },
    );
    let real = [crate::render::KinematicMoverInstance {
        mover_id: 3,
        transform: Mat4::IDENTITY,
    }];
    let look = GhostInstanceLook {
        opacity: 0.5,
        saturation: 0.0,
        tint: [1.0, 0.8, 0.6],
    };
    let ghosts = [0.0f32, 1.0].map(|x| KinematicGhostInstance {
        mover_id: 3,
        transform: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
        look,
    });
    let mut sprites = Vec::new();
    pack_ghost_sprite_instance(Vec3::new(0.0, 0.0, -3.0), 0, 1.0, 0.2, look, &mut sprites);
    let mut font = postretro_ui::text::build_font_system();
    for mode in GhostTransparency::ALL {
        renderer.set_ghost_transparency(mode);
        renderer.set_kinematic_mover_draws(&real, &real);
        renderer.set_kinematic_ghost_draws(&ghosts);
        renderer.set_billboard_ghost_draws([("ghost-proof", sprites.as_slice())]);
        assert!(renderer.full().kinematic_ghost.has_draws());
        assert!(renderer.full().billboard_ghost.has_draws());
        let before = renderer.queue.counts();
        renderer.update_per_frame_uniforms(Mat4::IDENTITY, Vec3::ZERO, 1.0);
        let encoder = record_window(&mut renderer, &mut font);
        renderer.submit_windowed_frame(encoder);
        assert_submit(&renderer, before, 1);
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
    }
    eprintln!("[UploadProof] mover and billboard ghost passes: blend and dither frames ran");
}

#[test]
fn options_fog_setter_reaches_the_next_frame_params_before_passes() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut fog: postretro_render_cpu::fog_volume::FogVolume = bytemuck::Zeroable::zeroed();
    fog.min = [-1.0; 3];
    fog.max_v = [1.0; 3];
    fog.density = 0.1;
    fog.half_diag = 1.0;
    fog.inv_half_ext = [1.0; 3];
    fog.tint = [1.0; 3];
    fog.saturation = 1.0;
    renderer.upload_fog_volumes(bytemuck::bytes_of(&fog), &[], 1);
    renderer.set_fog_step_size(0.375);
    let before = renderer.queue.counts();
    renderer.update_per_frame_uniforms(Mat4::IDENTITY, Vec3::ZERO, 1.0);
    let mut font = postretro_ui::text::build_font_system();
    let mut encoder = record_window(&mut renderer, &mut font);
    let probe = Probe::record(
        &renderer,
        &mut encoder,
        &renderer.full().fog.params_buffer,
        include_str!("fog_readback.wgsl"),
        112,
    );
    renderer.submit_windowed_frame(encoder);
    assert_submit(&renderer, before, 1);
    let bytes = probe.read(&renderer);
    assert_eq!(&bytes[76..80], &0.375f32.to_ne_bytes());
    assert!(
        site_writes(
            &renderer,
            "fog_pass.rs",
            include_str!("../fog_pass.rs"),
            "queue.write_buffer(&self.params_buffer"
        ) > 0
    );
    eprintln!("[UploadProof] options fog setter: 1 adapter case ran");
}

#[cfg(feature = "dev-tools")]
#[test]
fn devtools_probe_setter_between_uniforms_and_submit_stages_and_reaches_gpu() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let before = renderer.queue.counts();
    renderer.update_per_frame_uniforms(Mat4::IDENTITY, Vec3::ZERO, 1.0);
    let after_uniforms = renderer.queue.counts();
    let enabled = !renderer.probe_occlusion_enabled();
    renderer.set_probe_occlusion_enabled(enabled);
    assert_eq!(renderer.queue.counts().writes, after_uniforms.writes + 1);
    let mut font = postretro_ui::text::build_font_system();
    let mut encoder = record_window(&mut renderer, &mut font);
    let probe = Probe::record(
        &renderer,
        &mut encoder,
        renderer
            .level()
            .sh_volume_resources
            .grid_info_buffer_for_test(),
        include_str!("grid_readback.wgsl"),
        96,
    );
    renderer.submit_windowed_frame(encoder);
    assert_submit(&renderer, before, 1);
    assert_eq!(
        &probe.read(&renderer)[80..84],
        &u32::from(enabled).to_ne_bytes()
    );
    eprintln!("[UploadProof] devtools immediate probe setter: 1 adapter case ran");
}

/// A frame of `scene` with no surface to draw to, as a hidden window's.
fn skip_frame(
    renderer: &mut Renderer,
    font: &mut postretro_ui::text::FontSystem,
    scene: FrameScene<'_>,
) {
    let skipped = try_skip_frame(renderer, font, scene);
    skipped.expect("the frame runs");
}

/// [`skip_frame`], or the error the frame ended in.
fn try_skip_frame(
    renderer: &mut Renderer,
    font: &mut postretro_ui::text::FontSystem,
    scene: FrameScene<'_>,
) -> anyhow::Result<()> {
    renderer.inject_acquire_failure_for_test();
    let result = renderer.render_frame_indirect(
        font,
        camera(),
        &[],
        &[],
        &[],
        regions(),
        None,
        Mat4::IDENTITY,
        &[],
        1.0,
        CLEAR,
        scene,
    );
    assert!(result.frame?.is_none());
    Ok(())
}

// Regression: a hidden loading screen submits nothing, so no dropped memory
// left the ledger, and a failed growth that waits for it never tried again.
#[test]
fn dropped_memory_leaves_over_skipped_frames_that_submit_nothing() {
    use crate::render::gpu_create::GpuCreate;
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut font = postretro_ui::text::build_font_system();
    // The GPU has nothing left to do, so the drop waits on no work.
    skip_frame(&mut renderer, &mut font, FrameScene::Empty);
    let wait = wgpu::PollType::wait_indefinitely();
    renderer.device.poll(wait).unwrap();

    let submits = renderer.queue.counts().submits;
    let ledger = std::sync::Arc::clone(renderer.device.ledger());
    let epoch = ledger.current_epoch();
    drop(renderer.device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("dropped while hidden"),
        size: 64,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    }));
    assert!(ledger.is_pending_through(epoch));
    // The first closes the epoch, the next sees that its work is done.
    for _ in 0..2 {
        skip_frame(&mut renderer, &mut font, FrameScene::Empty);
    }
    assert_eq!(renderer.queue.counts().submits, submits);
    assert!(!ledger.is_pending_through(epoch));

    // Regression: a lost device's poll panicked out of the frame, so the app
    // ended with nothing saved.
    GpuDevice::panic_next_poll();
    let lost = try_skip_frame(&mut renderer, &mut font, FrameScene::Empty);
    let error = lost.expect_err("the frame ends in an error").to_string();
    assert!(error.contains("injected poll panic"), "{error}");
}

#[test]
fn acquire_failures_flush_each_frame_and_preserve_a_real_diff_gated_setter() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut font = postretro_ui::text::build_font_system();
    for enabled in [false, true] {
        let before = renderer.queue.counts();
        renderer.update_per_frame_uniforms(Mat4::IDENTITY, Vec3::ZERO, 1.0);
        renderer.set_probe_occlusion_enabled(enabled);
        skip_frame(
            &mut renderer,
            &mut font,
            FrameScene::World(&Default::default()),
        );
        assert_submit(&renderer, before, 1);
    }
    let before = renderer.queue.counts();
    // The CPU diff gate must suppress this write; the skip already delivered it.
    renderer.set_probe_occlusion_enabled(true);
    assert_eq!(renderer.queue.counts().writes, before.writes);
    renderer.update_per_frame_uniforms(Mat4::IDENTITY, Vec3::ZERO, 2.0);
    let mut encoder = record_window(&mut renderer, &mut font);
    let probe = Probe::record(
        &renderer,
        &mut encoder,
        renderer
            .level()
            .sh_volume_resources
            .grid_info_buffer_for_test(),
        include_str!("grid_readback.wgsl"),
        96,
    );
    renderer.submit_windowed_frame(encoder);
    assert_submit(&renderer, before, 1);
    assert_eq!(&probe.read(&renderer)[80..84], &1u32.to_ne_bytes());
    eprintln!("[UploadProof] acquire failure: 2 skips and 1 drawn adapter case ran");
}

#[test]
fn capture_warmup_sample_and_png_submit_their_own_staged_writes() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    for time in [1.25, 2.5] {
        let before = renderer.queue.counts();
        let result = renderer.capture_measurement_frame_indirect(
            camera(),
            &[],
            &[],
            &[],
            regions(),
            None,
            Mat4::IDENTITY,
            Vec3::ZERO,
            &[],
            &[],
            time,
            CLEAR,
            FrameScene::Empty,
        );
        result.frame.unwrap();
        assert_submit(&renderer, before, 1);
        assert_eq!(&read_frame_uniforms(&renderer)[84..88], &time.to_ne_bytes());
    }
    let before = renderer.queue.counts();
    let result = renderer.capture_frame_indirect(
        camera(),
        &[],
        &[],
        &[],
        regions(),
        None,
        Mat4::IDENTITY,
        Vec3::ZERO,
        &[],
        &[],
        3.75,
        CLEAR,
        FrameScene::Empty,
        FirstPersonPass::Omit,
    );
    assert_eq!(result.frame.unwrap().len(), 64 * 64 * 4);
    assert_submit(&renderer, before, 2); // Scene carries one batch; PNG readback carries none.
    assert_eq!(
        &read_frame_uniforms(&renderer)[84..88],
        &3.75f32.to_ne_bytes()
    );
    eprintln!("[UploadProof] capture warmup/sample/PNG: 3 adapter cases ran");
}

#[path = "renderer_tests/inventory.rs"]
mod inventory;
#[path = "renderer_ordering_tests.rs"]
mod ordering;

#[path = "renderer_tests/lifecycle.rs"]
mod lifecycle;

#[path = "renderer_tests/ui_text_timing.rs"]
mod ui_text_timing;

#[path = "renderer_tests/streamed_inventory.rs"]
#[cfg(feature = "dev-tools")]
mod streamed_inventory;

#[path = "renderer_tests/streamed_mover_channel.rs"]
mod streamed_mover_channel;

#[path = "renderer_tests/closet_mover_channel.rs"]
mod closet_mover_channel;

#[path = "renderer_tests/indirect_scale.rs"]
mod indirect_scale;

#[path = "renderer_tests/real_level.rs"]
mod real_level;

#[path = "renderer_tests/mover_channel_modes.rs"]
mod mover_channel_modes;

#[path = "renderer_tests/mover_channel_rest.rs"]
mod mover_channel_rest;

#[path = "renderer_tests/mover_channel_lag.rs"]
mod mover_channel_lag;

#[path = "renderer_tests/mover_closed_pose_ledger.rs"]
mod mover_closed_pose_ledger;
