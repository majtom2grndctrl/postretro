// Memory snapshots on a real device: init and level loads claim every creation, an
// unloaded set's rows leave once its work completes, a mid-load snapshot already claims
// the upload thread's creations, and every named gap is a row or named.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting); testing_guide.md §3 (GPU tests)

use std::sync::mpsc;

use postretro_memory::{Family, GapTreatment, MemorySnapshot, NAMED_GAPS, SwapchainRow};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_data::material::TextureMaterial;

use crate::render::fluid_reflection_frame_test_fixtures::{FRAME, base_view, capture_checked};
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::level_build::tests::{
    MODEL, build_fluid, dev_root, legacy_fixture, parsed_model, publish_retire, smoke_registration,
    take, tiers_now,
};
use crate::render::level_resource_set_tests::capture;
use crate::render::{LevelSetId, OFFSCREEN_SWAPCHAIN_ABSENT, Renderer, level_world_to_geometry};

/// The renderer's snapshot, failing with every unclaimed row by label.
fn assert_claimed(renderer: &Renderer, at: &str) -> MemorySnapshot {
    let snapshot = renderer.memory_snapshot();
    assert!(
        snapshot.unclaimed.is_empty(),
        "{at}: renderer creations landed in unclaimed: {:#?}",
        snapshot.unclaimed
    );
    snapshot
}

/// Bytes, live and pending-free, every family holds for the set `id`.
fn set_bytes(snapshot: &MemorySnapshot, id: LevelSetId) -> u64 {
    snapshot
        .families
        .iter()
        .filter(|row| row.lifetime == id.lifetime())
        .map(|row| row.bytes())
        .sum()
}

fn family_set_bytes(snapshot: &MemorySnapshot, family: Family, id: LevelSetId) -> u64 {
    snapshot
        .families
        .iter()
        .filter(|row| row.family == family && row.lifetime == id.lifetime())
        .map(|row| row.bytes())
        .sum()
}

/// Close the frame's memory epoch and wait for the GPU: every pending-free
/// row whose work is done leaves.
fn complete_and_wait(renderer: &Renderer) {
    renderer.queue.complete_frame();
    renderer
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

/// The legacy-SH level with a model and a sprite collection, built off-main.
fn build_legacy(renderer: &mut Renderer, fill: u8) -> LevelSetId {
    let fixture = legacy_fixture(fill);
    let (builder, mut pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
    fixture.queue(&builder, true);
    builder.finish();
    take(renderer, &mut pending).expect("the off-main build succeeds")
}

#[test]
fn renderer_creations_on_init_and_level_load_are_claimed() {
    let test = "renderer_creations_on_init_and_level_load_are_claimed";
    // Full init, then the legacy level off-main, published and drawn.
    {
        let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
            return;
        };
        let init = assert_claimed(&renderer, "full init");
        assert!(init.ledger_total.bytes_value() > Some(0));
        let id = build_legacy(&mut renderer, 0x5A);
        publish_retire(&mut renderer, id);
        capture(&mut renderer, true);
        let snapshot = assert_claimed(&renderer, "legacy level drawn");
        for family in [
            Family::WorldGeometry,
            Family::Materials,
            Family::Sh,
            Family::Lights,
            Family::Models,
            Family::Particles,
        ] {
            assert!(
                family_set_bytes(&snapshot, family, id) > 0,
                "{family} holds the set's rows"
            );
        }
    }

    // Streamed SH through the main-thread install.
    {
        let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
            return;
        };
        let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
        let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
        assert!(world.sh_stream_manifest().is_some(), "the fixture streams");
        let root = tempfile::tempdir().unwrap();
        let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
        renderer.install_textures(
            &world.texture_names,
            &world.texture_cache_keys,
            root.path(),
            &materials,
        );
        renderer.normalize_world_uvs(&mut world);
        let payloads = world.take_gpu_lighting_payloads();
        renderer
            .install_level_geometry(&level_world_to_geometry(&world, &materials), payloads)
            .expect("streamed install");
        renderer.install_fluid_surfaces(
            &world.environment_volumes.volumes,
            world.reflection_probes.as_ref(),
        );
        let snapshot = assert_claimed(&renderer, "streamed level installed");
        let id = renderer.level().id;
        assert!(family_set_bytes(&snapshot, Family::Sh, id) > 0);
    }

    // Fluid with its reflection targets at High, built off-main and drawn.
    {
        let Some(mut renderer) = offscreen_renderer_or_skip(test, FRAME, FRAME) else {
            return;
        };
        renderer.set_reflection_quality(FluidReflectionQuality::High);
        let tiers = tiers_now(&renderer);
        let id = build_fluid(&mut renderer, tiers);
        publish_retire(&mut renderer, id);
        capture_checked(&mut renderer, base_view());
        let snapshot = assert_claimed(&renderer, "fluid level drawn");
        assert!(family_set_bytes(&snapshot, Family::Fluid, id) > 0);
    }
    eprintln!("[MemoryProof] init and three level loads claimed every creation; ran on GPU");
}

// Pin M11: an unloaded set's rows stay pending-free until the work submitted
// before the unload completes, then leave.
#[test]
fn unloaded_level_rows_leave_after_completion() {
    let Some(mut renderer) =
        offscreen_renderer_or_skip("unloaded_level_rows_leave_after_completion", 16, 16)
    else {
        return;
    };
    let id = build_legacy(&mut renderer, 0x3C);
    publish_retire(&mut renderer, id);
    capture(&mut renderer, true);
    // The capture's own readback leaves first, so the totals below differ by
    // the set alone.
    complete_and_wait(&renderer);
    let loaded = renderer.memory_snapshot();
    assert_eq!(loaded.pending_free_bytes, 0);
    let bytes = set_bytes(&loaded, id);
    assert!(bytes > 0);

    renderer.release_level_resources();
    let released = renderer.memory_snapshot();
    assert_eq!(
        set_bytes(&released, id),
        bytes,
        "released rows stay until the work before the release completes"
    );
    assert_eq!(
        released.pending_free_bytes, bytes,
        "every row the set held is pending-free, and nothing else"
    );

    complete_and_wait(&renderer);
    let freed = renderer.memory_snapshot();
    assert_eq!(set_bytes(&freed, id), 0, "the unloaded set's rows left");
    assert_eq!(
        freed.ledger_total.bytes_value(),
        loaded
            .ledger_total
            .bytes_value()
            .map(|total| total - bytes as i64),
        "nothing but the set's rows left"
    );
}

// Pin M10: a snapshot taken while the build is held on the upload thread
// already holds that thread's creations, claimed.
#[test]
fn mid_load_snapshot_claims_upload_thread_resources() {
    let Some(mut renderer) =
        offscreen_renderer_or_skip("mid_load_snapshot_claims_upload_thread_resources", 16, 16)
    else {
        return;
    };
    let fixture = legacy_fixture(0x21);
    let (builder, mut pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
    let id = pending.id();
    let (reached, held) = mpsc::channel();
    let (resume, resumed) = mpsc::channel::<()>();
    fixture.queue(&builder, true);
    builder.test_part(move |_| {
        reached
            .send(postretro_memory::current_claim())
            .expect("the test waits for the held part");
        resumed.recv().expect("the test resumes the held part");
        Ok(())
    });
    builder.finish();

    let carried = held.recv().expect("the held part runs");
    assert_eq!(
        carried.map(|claim| claim.lifetime),
        Some(id.lifetime()),
        "the job carries its build's lifetime onto the upload thread"
    );
    let snapshot = assert_claimed(&renderer, "mid-load");
    for family in [Family::WorldGeometry, Family::Materials, Family::Models] {
        assert!(
            family_set_bytes(&snapshot, family, id) > 0,
            "{family}: the upload thread's creations are rows before the set exists"
        );
    }
    resume.send(()).expect("the held part waits");
    take(&mut renderer, &mut pending).expect("the build succeeds");
}

// The oracle carries the replaced set's materials into the next set when no
// textures were staged: their rows move to the new set's lifetime, so the
// retired set's figure leaves whole and the new set's holds them.
#[test]
fn carried_textures_report_under_the_new_set() {
    let Some(mut renderer) =
        offscreen_renderer_or_skip("carried_textures_report_under_the_new_set", 16, 16)
    else {
        return;
    };
    let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
    let root = tempfile::tempdir().unwrap();
    let install = |renderer: &mut Renderer, stage_textures: bool| {
        let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
        let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
        if stage_textures {
            renderer.install_textures(
                &world.texture_names,
                &world.texture_cache_keys,
                root.path(),
                &materials,
            );
        }
        renderer.normalize_world_uvs(&mut world);
        let payloads = world.take_gpu_lighting_payloads();
        renderer
            .install_level_geometry(&level_world_to_geometry(&world, &materials), payloads)
            .expect("streamed install");
        renderer.level().id
    };
    let first = install(&mut renderer, true);
    complete_and_wait(&renderer);
    let materials = family_set_bytes(&renderer.memory_snapshot(), Family::Materials, first);
    assert!(materials > 0, "the first set holds its materials");

    let second = install(&mut renderer, false);
    assert_ne!(first, second);
    complete_and_wait(&renderer);
    let snapshot = assert_claimed(&renderer, "carried materials");
    assert_eq!(
        family_set_bytes(&snapshot, Family::Materials, second),
        materials,
        "the carried materials read under the set holding them"
    );
    assert_eq!(set_bytes(&snapshot, first), 0, "the retired set left whole");
    eprintln!("[MemoryProof] carried materials re-tagged to the new set; ran on GPU");
}

// The oracle carries the replaced set's skinned models and sprite collections
// into the next set: their rows, each model's material textures and each
// sprite array included, move to the new set's lifetime, so the retired set's
// figure leaves whole.
#[test]
fn carried_models_and_sprites_report_under_the_new_set() {
    let test = "carried_models_and_sprites_report_under_the_new_set";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 16, 16) else {
        return;
    };
    let (_temp, path) = crate::render::sh_streaming::write_nine_cluster_prl();
    let root = tempfile::tempdir().unwrap();
    let install = |renderer: &mut Renderer| {
        let mut world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
        let materials = vec![TextureMaterial::DEFAULT; world.texture_names.len()];
        renderer.install_textures(
            &world.texture_names,
            &world.texture_cache_keys,
            root.path(),
            &materials,
        );
        renderer.normalize_world_uvs(&mut world);
        let payloads = world.take_gpu_lighting_payloads();
        renderer
            .install_level_geometry(&level_world_to_geometry(&world, &materials), payloads)
            .expect("streamed install");
        renderer.level().id
    };
    let first = install(&mut renderer);
    let dev = dev_root();
    assert!(
        renderer
            .upload_parsed_skinned_model(
                MODEL,
                &dev.join(MODEL),
                &Ok(parsed_model()),
                &dev.join("cache"),
            )
            .is_some()
    );
    renderer.register_smoke_collection(
        "proof",
        "smoke_puff",
        &dev.join("textures"),
        &dev.join("cache"),
        smoke_registration(),
    );
    complete_and_wait(&renderer);
    let loaded = renderer.memory_snapshot();
    let models = family_set_bytes(&loaded, Family::Models, first);
    let particles = family_set_bytes(&loaded, Family::Particles, first);
    assert!(particles > 0, "the first set holds its sprite arrays");
    let handle = postretro_model::ModelHandle::from(MODEL.to_string());
    let uploaded = renderer
        .level()
        .models
        .get(&handle)
        .expect("the model uploaded into the first set");
    assert!(
        !uploaded.material_textures.is_empty(),
        "the entry holds its material textures"
    );
    assert!(
        models > uploaded.vertex_buffer.size() + uploaded.index_buffer.size(),
        "the model's rows count its material textures beside its mesh buffers"
    );

    let second = install(&mut renderer);
    assert_ne!(first, second);
    complete_and_wait(&renderer);
    let snapshot = assert_claimed(&renderer, "carried models and sprites");
    assert_eq!(
        family_set_bytes(&snapshot, Family::Models, second),
        models,
        "the carried model, its material textures included, reads under the set holding it"
    );
    assert_eq!(
        family_set_bytes(&snapshot, Family::Particles, second),
        particles,
        "the carried sprite arrays read under the set holding them"
    );
    assert_eq!(set_bytes(&snapshot, first), 0, "the retired set left whole");
    let carried = renderer
        .level()
        .models
        .get(&handle)
        .expect("the model carried into the second set");
    for material in &carried.material_textures {
        assert_eq!(material.diffuse_texture.claim().lifetime, second.lifetime());
    }
    eprintln!("[MemoryProof] carried models and sprites re-tagged to the new set; ran on GPU");
}

#[test]
fn named_gaps_are_rows_or_named() {
    let Some(renderer) = offscreen_renderer_or_skip("named_gaps_are_rows_or_named", 16, 16) else {
        return;
    };
    let snapshot = renderer.memory_snapshot();
    let names: Vec<&str> = snapshot
        .named_gaps
        .iter()
        .map(|gap| gap.name.as_str())
        .collect();
    assert_eq!(names, NAMED_GAPS);
    for gap in &snapshot.named_gaps {
        match &gap.treatment {
            GapTreatment::LedgerRows { family } => assert_eq!(*family, Family::QuerySets),
            GapTreatment::DerivedRow { bytes } => {
                assert_eq!(Some(*bytes), snapshot.swapchain.bytes(), "{}", gap.name)
            }
            GapTreatment::InUnattributed { why } => {
                assert!(!why.is_empty(), "{}", gap.name);
                assert!(
                    snapshot.unattributed.covers.contains(&gap.name),
                    "{} is named in unattributed",
                    gap.name
                );
            }
            GapTreatment::Absent { reason } => assert!(!reason.is_empty(), "{}", gap.name),
        }
    }
    assert_eq!(
        snapshot.swapchain,
        SwapchainRow::absent(OFFSCREEN_SWAPCHAIN_ABSENT)
    );
    // An allocator report, where the backend gives one, is what
    // `unattributed` is taken from.
    let allocated = snapshot.independent_totals[0].bytes_value();
    assert_eq!(
        snapshot.unattributed.total.bytes_value(),
        allocated.map(|bytes| bytes - snapshot.ledger_total.bytes_value().unwrap())
    );
    eprintln!(
        "[MemoryProof] gaps named; unattributed {:?} on {}; ran on GPU",
        snapshot.unattributed.total.bytes_value(),
        snapshot.ledger_total.scope.platform
    );
}
