// Memory snapshots on a real device: init, level loads and a resize claim every creation, an
// unloaded set's rows leave once its work completes, a mid-load snapshot already claims
// the upload thread's creations, and every named gap is a row or named.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting); testing_guide.md §3 (GPU tests)

use std::sync::mpsc;

use postretro_memory::{Family, GapTreatment, MemorySnapshot, NAMED_GAPS, Source, SwapchainRow};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::render_extent::RenderResolutionPolicy;
use postretro_render_data::material::TextureMaterial;

use crate::render::fluid_reflection_frame_test_fixtures::{FRAME, base_view, capture_checked};
use crate::render::gpu_test_harness::offscreen_renderer_or_skip;
use crate::render::level_build::tests::{
    MODEL, build_fluid, dev_root, legacy_fixture, parsed_model, publish_retire, smoke_registration,
    take, tiers_now,
};
use crate::render::level_resource_set_tests::capture;
use crate::render::{
    LevelSetId, OFFSCREEN_SWAPCHAIN_ABSENT, PreviousLevelSet, Renderer, level_world_to_geometry,
};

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

/// A representative renderer life: full init; the legacy level built off-main,
/// published and drawn; streamed SH through the main-thread install; fluid
/// with its reflection targets at High; a resize and a tier change beside a
/// resident set and a held build. `check` reads the renderer at each
/// stage and returns what it found; the stages' results come back in order,
/// each with the set it drew (none at init). `None` when no GPU is available.
fn representative_loads<T>(
    test: &str,
    mut check: impl FnMut(&Renderer, &str) -> T,
) -> Option<Vec<(T, Option<LevelSetId>)>> {
    let mut out = Vec::new();
    // Full init, then the legacy level off-main, published and drawn.
    {
        let mut renderer = offscreen_renderer_or_skip(test, 16, 16)?;
        let init = check(&renderer, "full init");
        out.push((init, None));
        let id = build_legacy(&mut renderer, 0x5A);
        publish_retire(&mut renderer, id);
        capture(&mut renderer, true);
        out.push((check(&renderer, "legacy level drawn"), Some(id)));
    }

    // Streamed SH through the main-thread install.
    {
        let mut renderer = offscreen_renderer_or_skip(test, 16, 16)?;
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
        let id = renderer.level().id;
        out.push((check(&renderer, "streamed level installed"), Some(id)));
    }

    // Fluid with its reflection targets at High, built off-main and drawn.
    {
        let mut renderer = offscreen_renderer_or_skip(test, FRAME, FRAME)?;
        renderer.set_reflection_quality(FluidReflectionQuality::High);
        let tiers = tiers_now(&renderer);
        let id = build_fluid(&mut renderer, tiers);
        publish_retire(&mut renderer, id);
        capture_checked(&mut renderer, base_view());
        out.push((check(&renderer, "fluid level drawn"), Some(id)));
    }

    // A resize and a reflection tier change with the fluid level active, the
    // legacy level kept resident and a third build held on the upload thread.
    // No family scope is open on these paths, so every target they recreate
    // must claim itself; and the resident set and the held build still bind
    // the old scene targets, whose rows must stay while that memory lives.
    {
        let mut renderer = offscreen_renderer_or_skip(test, FRAME, FRAME)?;
        renderer.set_reflection_quality(FluidReflectionQuality::High);
        let resident = build_legacy(&mut renderer, 0x44);
        publish_retire(&mut renderer, resident);
        let tiers = tiers_now(&renderer);
        let id = build_fluid(&mut renderer, tiers);
        renderer.publish_level_set(id, PreviousLevelSet::KeepResident);
        capture_checked(&mut renderer, base_view());

        let fixture = legacy_fixture(0x66);
        let (builder, mut pending) = renderer.begin_level_set_build(renderer.level_build_tiers());
        let (reached, held) = mpsc::channel();
        let (resume, resumed) = mpsc::channel::<()>();
        fixture.queue(&builder, false);
        builder.test_part(move |_| {
            reached.send(()).expect("the stage waits for the held part");
            resumed.recv().expect("the stage resumes the held part");
            Ok(())
        });
        builder.finish();
        held.recv().expect("the held part runs");

        renderer.set_render_resolution(RenderResolutionPolicy::Fixed { divisor: 2 });
        renderer.record_surface_size(FRAME + 32, FRAME + 16);
        let change = renderer.commit_extents().expect("the extents changed");
        assert!(change.scene_changed, "the scene targets rebuild");
        renderer.set_reflection_quality(FluidReflectionQuality::Ultra);

        // The active set's reflection target is recreated on the resize; it
        // still reads under that set.
        let ledger = renderer.device.ledger().snapshot();
        let targets: Vec<_> = ledger
            .rows
            .iter()
            .filter(|row| {
                row.state == postretro_memory::RowState::Live
                    && row.row.label.as_deref() == Some("Fluid Reflection Target")
            })
            .map(|row| (row.row.family, row.row.lifetime))
            .collect();
        assert!(
            !targets.is_empty(),
            "the fluid set holds a reflection target"
        );
        assert!(
            targets
                .iter()
                .all(|claim| *claim == (Family::Fluid, id.lifetime())),
            "the recreated reflection target reads under the active set: {targets:?}"
        );

        let found = check(&renderer, "resized with a resident set and a held build");
        resume.send(()).expect("the held part waits");
        take(&mut renderer, &mut pending).expect("the held build succeeds");
        drop(fixture);
        out.push((found, Some(id)));
    }
    Some(out)
}

#[test]
fn renderer_creations_on_init_and_level_load_are_claimed() {
    let test = "renderer_creations_on_init_and_level_load_are_claimed";
    let Some(stages) = representative_loads(test, assert_claimed) else {
        return;
    };
    let [
        (init, None),
        (legacy, Some(legacy_id)),
        (streamed, Some(streamed_id)),
        (fluid, Some(fluid_id)),
        (resized, Some(resized_id)),
    ] = stages.as_slice()
    else {
        panic!("five stages");
    };
    assert!(init.ledger_total.bytes_value() > Some(0));
    for family in [
        Family::WorldGeometry,
        Family::Materials,
        Family::Sh,
        Family::Lights,
        Family::Models,
        Family::Particles,
    ] {
        assert!(
            family_set_bytes(legacy, family, *legacy_id) > 0,
            "{family} holds the set's rows"
        );
    }
    assert!(family_set_bytes(streamed, Family::Sh, *streamed_id) > 0);
    assert!(family_set_bytes(fluid, Family::Fluid, *fluid_id) > 0);
    assert!(family_set_bytes(resized, Family::Fluid, *resized_id) > 0);
    eprintln!(
        "[MemoryProof] init, three level loads and a resize claimed every creation; ran on GPU"
    );
}

/// Allocations another crate makes on the renderer's device, past the
/// creation chokepoint, by the label each gives its allocator allocations.
/// Each is a named gap counted in `unattributed`.
const FOREIGN_ALLOCATIONS: &[LabelPattern] = &[
    // wgpu-core: the zero-init buffer, indirect draw and dispatch validation
    // buffers, the default external-texture params buffer, queue-write
    // staging. The `wgpu_staging` gap.
    LabelPattern::Prefix("(wgpu internal) "),
    // wgpu-hal DX12: one sampler index buffer per bind group that binds a
    // sampler, named `<bind group label> (Internal Sampler Index Buffer)`, or
    // bare for an unlabelled group. Owned by wgpu with the bind group.
    LabelPattern::Contains("Internal Sampler Index Buffer"),
    // glyphon: its glyph atlases, text vertices and viewport params. The
    // `glyphon` gap.
    LabelPattern::Prefix("glyphon "),
    // egui-wgpu: the debug panel's textures, vertex, index and uniform
    // buffers. The `egui_wgpu` gap.
    LabelPattern::Prefix("egui_"),
];

enum LabelPattern {
    Prefix(&'static str),
    Contains(&'static str),
}

impl LabelPattern {
    fn matches(&self, label: &str) -> bool {
        match self {
            LabelPattern::Prefix(prefix) => label.starts_with(prefix),
            LabelPattern::Contains(part) => label.contains(part),
        }
    }
}

/// The name wgpu-hal gives an allocation whose resource has no label.
fn allocation_name(row: &postretro_memory::Row) -> &str {
    match (&row.label, row.kind) {
        (Some(label), _) => label,
        (None, postretro_memory::ResourceKind::Texture) => "Unlabeled texture",
        (None, _) => "Unlabeled buffer",
    }
}

/// Every renderer-labelled allocator allocation without a live ledger row,
/// matched by label and count once the device is idle; `None` when the
/// backend gives no allocator report.
fn allocations_without_rows(renderer: &Renderer) -> Option<Vec<String>> {
    complete_and_wait(renderer);
    let report = renderer.device.generate_allocator_report()?;
    let mut rows = std::collections::HashMap::<&str, usize>::new();
    let snapshot = renderer.device.ledger().snapshot();
    for row in &snapshot.rows {
        if row.state == postretro_memory::RowState::Live {
            *rows.entry(allocation_name(&row.row)).or_default() += 1;
        }
    }
    let mut allocations = std::collections::BTreeMap::<&str, (usize, u64)>::new();
    for allocation in &report.allocations {
        let entry = allocations.entry(allocation.name.as_str()).or_default();
        entry.0 += 1;
        entry.1 += allocation.size;
    }
    Some(
        allocations
            .into_iter()
            .filter(|(name, _)| !FOREIGN_ALLOCATIONS.iter().any(|p| p.matches(name)))
            .filter_map(|(name, (count, bytes))| {
                let held = rows.get(name).copied().unwrap_or(0);
                (count > held)
                    .then(|| format!("{name}: {count} allocations ({bytes} B), {held} live rows"))
            })
            .collect(),
    )
}

// Every allocation the renderer makes has a live ledger row for as long as
// its memory lives: a tracked handle dropped while a view or bind group keeps
// the resource alive shows here as an allocation with no row.
#[test]
fn renderer_allocations_all_have_ledger_rows() {
    let test = "renderer_allocations_all_have_ledger_rows";
    let Some(stages) = representative_loads(test, |renderer, at| {
        (at.to_owned(), allocations_without_rows(renderer))
    }) else {
        return;
    };
    let mut missing = Vec::new();
    for ((at, found), _) in &stages {
        let Some(found) = found else {
            eprintln!("skipping {test}: the backend gives no allocator report");
            return;
        };
        missing.extend(found.iter().map(|line| format!("{at}: {line}")));
    }
    assert!(
        missing.is_empty(),
        "renderer allocations without a live ledger row:\n{}",
        missing.join("\n")
    );
    eprintln!("[MemoryProof] every renderer allocation has a live ledger row; ran on GPU");
}

// An unloaded set's rows stay pending-free until the work submitted before
// the unload completes, then leave.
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

// A snapshot taken while the build is held on the upload thread already
// holds that thread's creations, claimed.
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
        &[dev.join("textures")],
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
    // `unattributed` names the independent total it was taken from: the
    // allocator report on DX12 and Vulkan, the Metal device's total on
    // Metal. That total less the ledger's is the difference.
    let Source::Unattributed { independent } = &snapshot.unattributed.total.source else {
        panic!(
            "unattributed has its own source: {:?}",
            snapshot.unattributed.total.source
        );
    };
    let taken_from = independent.as_deref().map(|source| {
        snapshot
            .independent_totals
            .iter()
            .find(|total| total.source == *source)
            .expect("the total unattributed names is listed")
            .bytes_value()
            .expect("unattributed is taken only from a total with bytes")
    });
    assert_eq!(
        snapshot.unattributed.total.bytes_value(),
        taken_from.map(|bytes| bytes - snapshot.ledger_total.bytes_value().unwrap())
    );
    eprintln!(
        "[MemoryProof] gaps named; unattributed {:?} on {}; ran on GPU",
        snapshot.unattributed.total.bytes_value(),
        snapshot.ledger_total.scope.platform
    );
}
