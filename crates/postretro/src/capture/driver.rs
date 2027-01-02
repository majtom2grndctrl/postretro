// Synchronous offscreen capture of world geometry and authored receivers.
// See: context/lib/rendering_pipeline.md §7.8

use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};

use super::cpu_windows::CaptureCpuWindows;
#[cfg(test)]
use glam::{Mat4, Vec3};
#[cfg(test)]
use postretro_entities::ComponentKind;
#[cfg(test)]
use postretro_entities::EntityRegistry;

use super::prepared::PreparedCapture;
use super::publish::{
    preflight_output_path, publish_capture, publish_staged_measurement_report,
    reject_output_source_aliases, reject_path_alias, require_whole_level, stage_measurement_report,
};
use super::report::measurement_report;
use super::scene::parse_scene;
#[cfg(test)]
use super::scene::{ForcedAnimLight, ForcedPromotion};
#[cfg(test)]
use super::setup::{
    capture_mover_probe_channel, capture_static_lights_and_shadow_selection,
    capture_view_projection, forced_active_animation_descriptor,
    resolve_forced_active_animation_slots, resolve_forced_promotion_rows,
    validate_forced_animation_slot_bounds,
};
#[cfg(test)]
use super::view::CameraPose;
#[cfg(test)]
use crate::render::{CapturePromotionPin, CapturePromotionRow};

#[cfg(test)]
use super::receivers::{
    CaptureCullViews, capture_mesh_models, collect_capture_receiver_draws,
    collect_capture_receiver_draws_with_mirror, spawn_capture_receiver_registry,
};
#[cfg(test)]
use crate::camera;
#[cfg(test)]
use crate::runtime_movers::KinematicMoverRenderCollector;
#[cfg(test)]
use crate::scripting_systems::light_bridge::LightBridge;
#[cfg(test)]
use crate::scripting_systems::mesh_render::MeshRenderCollector;
#[cfg(test)]
use postretro_entities::ComponentValue;
#[cfg(test)]
use postretro_visibility::VisibleCells;

/// Entry point wired from `startup::build_session`. Capture performs all work
/// synchronously and always terminates, preventing winit startup on both success
/// and failure.
pub(crate) fn run_capture(scene_arg: Option<&str>) -> ! {
    match run_capture_inner(scene_arg) {
        Ok(()) => {
            crate::telemetry::end_run_before_exit(0, "capture");
            std::process::exit(0)
        }
        Err(err) => {
            eprintln!("[Capture] {err:#}");
            crate::telemetry::end_run_before_exit(1, &format!("capture: {err:#}"));
            std::process::exit(1);
        }
    }
}

fn run_capture_inner(scene_arg: Option<&str>) -> Result<()> {
    let scene_arg =
        scene_arg.ok_or_else(|| anyhow!("`--capture` requires a scene JSON path argument"))?;
    let scene_path = Path::new(scene_arg);
    let text = fs::read_to_string(scene_path)
        .with_context(|| format!("failed to read capture scene `{scene_arg}`"))?;
    let scene = parse_scene(&text)?;

    let map_path = Path::new(&scene.map);
    if !map_path.is_file() {
        bail!("map not found: `{}`", scene.map);
    }
    let output_path = Path::new(&scene.output);
    reject_output_source_aliases(output_path, map_path, scene_path)?;
    preflight_output_path(output_path)?;

    let report_path = scene
        .measurement
        .as_ref()
        .map(|measurement| {
            let report_path = Path::new(&measurement.report);
            reject_output_source_aliases(report_path, map_path, scene_path)?;
            reject_path_alias(report_path, output_path, "capture PNG output")?;
            preflight_output_path(report_path)?;
            Ok::<_, anyhow::Error>(report_path)
        })
        .transpose()?;

    let mut prepared = PreparedCapture::prepare(&scene)?;
    // Everything a static scene draws is installed by now.
    require_whole_level(prepared.renderer())?;

    if let Some(measurement) = &scene.measurement {
        let map_bytes = fs::metadata(map_path)
            .with_context(|| format!("failed to inspect capture map `{}`", map_path.display()))?
            .len();
        let mut cpu_windows = CaptureCpuWindows::new(prepared.cpu_stages().gate());
        for _ in 0..measurement.warmup_frames {
            let _ = prepared.capture_measurement_frame()?;
            cpu_windows.fold_sample(prepared.cpu_stages());
        }
        // Warmup may have completed a full timing window. It belongs to setup,
        // never to sample statistics or report output.
        prepared.reset_measurement_timing();
        cpu_windows.reset();

        let mut cpu_samples_ms = Vec::with_capacity(measurement.sample_frames as usize);
        let mut gpu_windows = Vec::new();
        for _ in 0..measurement.sample_frames {
            let sample_start = Instant::now();
            if let Some(window) = prepared.capture_measurement_frame()? {
                gpu_windows.push(window);
            }
            cpu_windows.fold_sample(prepared.cpu_stages());
            cpu_samples_ms.push(sample_start.elapsed().as_secs_f64() * 1000.0);
        }

        let report = measurement_report(
            &scene,
            map_bytes,
            capture_git_revision(),
            prepared.adapter().clone(),
            prepared.sh_residency_report()?,
            prepared.lightmap_residency_report(),
            cpu_samples_ms,
            prepared.measurement_timing_state(),
            prepared.measurement_partial_timing_frames(),
            gpu_windows,
            cpu_windows.report(),
        )
        .with_lightmap_streaming(prepared.lightmap_streaming())
        .with_reflection_probe_residency(
            prepared.reflection_probe_residency_report(),
            prepared.probe_residency(),
        )
        .with_planar_reflection(prepared.planar_report())
        .with_memory(prepared.memory_report());
        let staged_report = stage_measurement_report(
            report_path.expect("measurement report path was preflighted"),
            &report,
        )?;

        // The only readback is after all timed work. `scene_color` readback is
        // already RGBA8 sRGB; PNG publication remains the legacy atomic path.
        let rgba = prepared.capture_measurement_output_frame()?;
        publish_capture(
            output_path,
            &rgba,
            prepared.resolution(),
            prepared.renderer(),
        )?;
        publish_staged_measurement_report(
            staged_report,
            report_path.expect("measurement report path was preflighted"),
        )?;
    } else {
        let rgba = prepared.capture_frame()?;

        // `scene_color` readback is already RGBA8 sRGB. Write only after all
        // rendering succeeded, so invalid input or GPU failures never touch output.
        publish_capture(
            output_path,
            &rgba,
            prepared.resolution(),
            prepared.renderer(),
        )?;
    }

    Ok(())
}

fn capture_git_revision() -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let revision = String::from_utf8(output.stdout).ok()?;
    let revision = revision.trim();
    (!revision.is_empty()).then(|| revision.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_view_projection_uses_pitch_in_look_direction() {
        let camera = CameraPose {
            position: [0.0, 0.0, 0.0],
            yaw_deg: 0.0,
            pitch_deg: 30.0,
            fov_deg: 100.0,
        };
        let view_proj = capture_view_projection(&camera, 1280, 720);
        let expected = glam::camera::rh::proj::directx::perspective(
            2.0 * ((camera.fov_deg.to_radians() / 2.0).tan() / (1280.0 / 720.0)).atan(),
            1280.0 / 720.0,
            camera::NEAR,
            camera::FAR,
        ) * glam::camera::rh::view::look_at_mat4(
            Vec3::ZERO,
            Vec3::new(
                0.0,
                30.0_f32.to_radians().sin(),
                -30.0_f32.to_radians().cos(),
            ),
            Vec3::Y,
        );
        assert_mat4_approx_eq(view_proj, expected, 1.0e-6);
    }

    #[test]
    fn capture_view_projection_honors_scene_fov() {
        let narrow = CameraPose {
            position: [0.0, 0.0, 0.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            fov_deg: 60.0,
        };
        let wide = CameraPose {
            fov_deg: 130.0,
            ..narrow.clone()
        };
        let narrow_projection = capture_view_projection(&narrow, 1280, 720);
        let wide_projection = capture_view_projection(&wide, 1280, 720);
        assert_ne!(narrow_projection, wide_projection);
    }

    // Regression: passing the full light list fixed shadowmask indexing but
    // also introduced dynamic lights into captures that were static-only.
    #[test]
    fn capture_lights_remain_static_only_and_remap_shadow_selection() {
        let lights = [
            test_light(true, 1.0),
            test_light(false, 2.0),
            test_light(true, 3.0),
            test_light(false, 4.0),
        ];

        let influences =
            [1.0, 2.0, 3.0, 4.0].map(|radius| postretro_render_data::influence::LightInfluence {
                center: glam::Vec3::splat(radius),
                radius,
            });
        let (captured, captured_influences, selection) =
            capture_static_lights_and_shadow_selection(&lights, &influences, &[3, 0, 1, 99]);

        assert_eq!(captured.len(), 2, "capture must retain two static lights");
        assert!(
            (captured[0].intensity - 2.0).abs() < f32::EPSILON
                && (captured[1].intensity - 4.0).abs() < f32::EPSILON,
            "capture must retain the pre-change static-only compact order",
        );
        assert!(captured.iter().all(|light| !light.is_dynamic));
        assert!(
            (captured_influences[0].center - influences[1].center).length_squared() < f32::EPSILON
                && (captured_influences[0].radius - influences[1].radius).abs() < f32::EPSILON
                && (captured_influences[1].center - influences[3].center).length_squared()
                    < f32::EPSILON
                && (captured_influences[1].radius - influences[3].radius).abs() < f32::EPSILON,
            "capture must retain influence values in static-light compact order",
        );
        assert_eq!(
            selection,
            vec![1, u32::MAX, 0, u32::MAX],
            "selection order must stay channel-aligned while indices move into compact static space",
        );
    }

    /// Id 57's namespace-0 records name global lights; capture moves them
    /// into the compact static space its selection uses, so the renderer
    /// finds each record's selection slot. Other namespaces keep theirs.
    #[test]
    fn capture_moves_mover_channel_static_lights_into_the_selection_space() {
        use postretro_level_format::mover_probe_channel::{
            MoverDirectRecord, MoverLightNamespace, MoverPayloadPlacement, MoverProbeChannelSection,
        };
        let lights = [
            test_light(true, 1.0),
            test_light(false, 2.0),
            test_light(true, 3.0),
            test_light(false, 4.0),
        ];
        let record = |namespace, light_index| MoverDirectRecord {
            namespace,
            carries_own_tile: false,
            light_index,
            probe_mask: 1,
        };
        let section = MoverProbeChannelSection {
            affinity_factor: 4,
            affinity_dims: [1, 1, 1],
            direct_placement: MoverPayloadPlacement::Resident,
            bounce_placement: MoverPayloadPlacement::Resident,
            cells: Vec::new(),
            direct_offsets: Vec::new(),
            direct_records: vec![
                record(MoverLightNamespace::StaticLight, 1),
                record(MoverLightNamespace::StaticLight, 3),
                record(MoverLightNamespace::AnimatedBaked, 3),
                record(MoverLightNamespace::BakeOnlyStaticLight, 0),
            ],
            mover_offsets: Vec::new(),
            direct_movers: Vec::new(),
            visibility: Vec::new(),
            own_tiles: Vec::new(),
            bounce_offsets: Vec::new(),
            bounce_entries: Vec::new(),
            bounce_tiles: Vec::new(),
            depth_records: Vec::new(),
            depth_tiles: Vec::new(),
            mover_records: Vec::new(),
        };
        let (_, _, selection) = capture_static_lights_and_shadow_selection(&lights, &[], &[1, 3]);
        let moved = capture_mover_probe_channel(&lights, Some(&section)).expect("section");
        let indices: Vec<u32> = moved
            .direct_records
            .iter()
            .map(|record| record.light_index)
            .collect();
        assert_eq!(indices, vec![0, 1, 3, 0]);
        assert_eq!(
            &indices[..2],
            &selection[..],
            "the selection names the same lights"
        );
        assert!(capture_mover_probe_channel(&lights, None).is_none());
    }

    #[test]
    fn absent_force_active_leaves_baked_descriptors_unmodified() {
        let writes = resolve_forced_active_animation_slots(&[test_light(false, 1.0)], None)
            .expect("absent force_active must not fail");
        assert!(
            writes.is_empty(),
            "without authored state, capture must leave install_level_geometry's baked descriptors intact"
        );
    }

    #[test]
    fn force_active_resolves_every_matching_animated_slot_once_in_stable_order() {
        let mut first = test_light(true, 1.0);
        first.tags = vec!["alarm_light".into()];
        first.animated_slot = Some(7);
        let mut second = test_light(false, 2.0);
        second.tags = vec!["alarm_light".into()];
        second.animated_slot = Some(3);
        let mut duplicate_slot = test_light(false, 3.0);
        duplicate_slot.tags = vec!["alarm_light".into()];
        duplicate_slot.animated_slot = Some(7);
        let forced = [ForcedAnimLight {
            tag: "alarm_light".into(),
            radiance: [4.0, 0.0, 0.0],
        }];

        let forward = resolve_forced_active_animation_slots(
            &[first.clone(), second.clone(), duplicate_slot.clone()],
            Some(&forced),
        )
        .expect("tag must resolve");
        let reversed =
            resolve_forced_active_animation_slots(&[duplicate_slot, second, first], Some(&forced))
                .expect("tag must resolve after map-light reordering");

        let expected = vec![(3, [4.0, 0.0, 0.0]), (7, [4.0, 0.0, 0.0])];
        assert_eq!(forward, expected);
        assert_eq!(reversed, expected);
    }

    #[test]
    fn force_active_rejects_unknown_map_light_tag() {
        let forced = [ForcedAnimLight {
            tag: "unknown_light".into(),
            radiance: [4.0, 0.0, 0.0],
        }];
        let err = resolve_forced_active_animation_slots(&[test_light(false, 1.0)], Some(&forced))
            .expect_err("unknown tag must not silently skip");
        assert!(err.to_string().contains("unknown_light"));
    }

    #[test]
    fn force_active_rejects_slots_outside_real_installed_descriptors() {
        let writes = [(3, [4.0, 0.0, 0.0])];
        for count in [0, 3] {
            let error = validate_forced_animation_slot_bounds(&writes, count)
                .expect_err("invalid slots must fail before renderer's no-op write");
            assert!(error.to_string().contains("animated slot 3"));
        }
        assert!(validate_forced_animation_slot_bounds(&writes, 4).is_ok());
        assert!(validate_forced_animation_slot_bounds(&[], 0).is_ok());
    }

    #[test]
    fn force_promotion_resolves_the_section_45_row_not_the_descriptor_slot() {
        let mut alarm = test_light(false, 1.0);
        alarm.tags = vec!["alarm_light".into()];
        alarm.animated_slot = Some(7);
        let section = postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection {
            affinity_factor: 4,
            affinity_dims: [0; 3],
            tile_dimension: 6,
            tile_border: 1,
            animation_descriptor_indices: vec![19, 7],
            valid_probe_masks: Vec::new(),
            cell_levels: Vec::new(),
            affinity_offsets: vec![0],
            affinity_lights: vec![1],
            delta_subblocks: Vec::new(),
        };
        let forced = [ForcedPromotion {
            tag: "alarm_light".into(),
            weight: 0.75,
        }];

        assert_eq!(
            resolve_forced_promotion_rows(&[alarm], Some(&section), &[], Some(&forced))
                .expect("tagged animated light must resolve"),
            vec![pinned(
                CapturePromotionRow::AnimatedBaked(1),
                0.75,
                "alarm_light"
            )],
            "the renderer weight state is keyed by raw AnimatedBakedLights row, not descriptor slot 7"
        );
    }

    // Regression: capture used the tag-matched duplicate while runtime joins
    // each raw roster row to the first static light carrying that slot.
    #[test]
    fn force_promotion_rejects_tag_on_shadowed_duplicate_animated_slot() {
        let mut runtime_owner = test_light(false, 1.0);
        runtime_owner.tags = vec!["first_light".into()];
        runtime_owner.animated_slot = Some(7);
        let mut shadowed_duplicate = test_light(false, 2.0);
        shadowed_duplicate.tags = vec!["alarm_light".into()];
        shadowed_duplicate.animated_slot = Some(7);
        let section = postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection {
            affinity_factor: 4,
            affinity_dims: [0; 3],
            tile_dimension: 6,
            tile_border: 1,
            animation_descriptor_indices: vec![7],
            valid_probe_masks: Vec::new(),
            cell_levels: Vec::new(),
            affinity_offsets: vec![0],
            affinity_lights: vec![0],
            delta_subblocks: Vec::new(),
        };
        let forced = [ForcedPromotion {
            tag: "alarm_light".into(),
            weight: 0.75,
        }];

        let error = resolve_forced_promotion_rows(
            &[runtime_owner, shadowed_duplicate],
            Some(&section),
            &[],
            Some(&forced),
        )
        .expect_err("capture must not promote a different duplicate than runtime");

        assert!(
            error.to_string().contains("duplicate animated slot 7")
                && error.to_string().contains("first static map light"),
            "capture must report the raw-roster identity conflict: {error:#}",
        );

        let mut runtime_owner = test_light(false, 1.0);
        runtime_owner.tags = vec!["first_light".into()];
        runtime_owner.animated_slot = Some(7);
        let mut shadowed_duplicate = test_light(false, 2.0);
        shadowed_duplicate.tags = vec!["alarm_light".into()];
        shadowed_duplicate.animated_slot = Some(7);
        let owner_forced = [ForcedPromotion {
            tag: "first_light".into(),
            weight: 0.5,
        }];
        assert_eq!(
            resolve_forced_promotion_rows(
                &[runtime_owner, shadowed_duplicate],
                Some(&section),
                &[],
                Some(&owner_forced),
            )
            .expect("the runtime-owned duplicate identity remains forceable"),
            vec![pinned(
                CapturePromotionRow::AnimatedBaked(0),
                0.5,
                "first_light"
            )],
        );
    }

    #[test]
    fn force_promotion_rejects_animated_lights_missing_from_section_45() {
        let mut alarm = test_light(false, 1.0);
        alarm.tags = vec!["alarm_light".into()];
        alarm.animated_slot = Some(7);
        let section = postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection {
            affinity_factor: 4,
            affinity_dims: [0; 3],
            tile_dimension: 6,
            tile_border: 1,
            animation_descriptor_indices: vec![19],
            valid_probe_masks: Vec::new(),
            cell_levels: Vec::new(),
            affinity_offsets: vec![0],
            affinity_lights: Vec::new(),
            delta_subblocks: Vec::new(),
        };
        let forced = [ForcedPromotion {
            tag: "alarm_light".into(),
            weight: 0.5,
        }];

        let error = resolve_forced_promotion_rows(&[alarm], Some(&section), &[], Some(&forced))
            .expect_err("a descriptor without an AnimatedBakedLights row cannot promote");
        assert!(error.to_string().contains("section-45"));
    }

    // Regression: a descriptor-only roster row reached the renderer and failed
    // later with the misleading "did not win a shadow-pool slot" error.
    #[test]
    fn force_promotion_rejects_section_45_row_without_affinity_delta() {
        let mut alarm = test_light(false, 1.0);
        alarm.tags = vec!["alarm_light".into()];
        alarm.animated_slot = Some(7);
        let section = postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection {
            affinity_factor: 4,
            affinity_dims: [0; 3],
            tile_dimension: 6,
            tile_border: 1,
            animation_descriptor_indices: vec![7],
            valid_probe_masks: Vec::new(),
            cell_levels: Vec::new(),
            affinity_offsets: vec![0],
            affinity_lights: Vec::new(),
            delta_subblocks: Vec::new(),
        };
        let forced = [ForcedPromotion {
            tag: "alarm_light".into(),
            weight: 0.5,
        }];

        let error = resolve_forced_promotion_rows(&[alarm], Some(&section), &[], Some(&forced))
            .expect_err("a row without a direct delta cannot be promoted");
        assert!(
            error.to_string().contains("no affinity/direct delta")
                && error.to_string().contains("not promotion-eligible"),
            "capture must reject the ineligible row at configuration time: {error:#}",
        );
    }

    #[test]
    fn force_promotion_resolves_a_selected_static_light_to_its_selection_index() {
        let dynamic = test_light(true, 1.0);
        let unselected = test_light(false, 1.0);
        let mut doorway = test_light(false, 2.0);
        doorway.tags = vec!["doorway_light".into()];
        let forced = [ForcedPromotion {
            tag: "doorway_light".into(),
            weight: 0.0,
        }];

        // EntityShadowLights holds map-light indices; the renderer's selection
        // index is the position in that list, not the map-light index.
        assert_eq!(
            resolve_forced_promotion_rows(
                &[dynamic, unselected, doorway],
                None,
                &[2],
                Some(&forced),
            )
            .expect("a selected static light must resolve without section 45"),
            vec![pinned(
                CapturePromotionRow::SelectedStatic(0),
                0.0,
                "doorway_light"
            )],
        );
    }

    // A static light the compiler never selected cannot hold a slot, so a
    // pinned w on it would change nothing and a capture row would pass
    // vacuously. Resolution must name it instead.
    #[test]
    fn force_promotion_rejects_a_static_light_the_compiler_did_not_select() {
        let mut selected = test_light(false, 2.0);
        selected.tags = vec!["bright_room".into()];
        let mut unselected = test_light(false, 1.0);
        unselected.tags = vec!["bright_room".into()];
        let forced = [ForcedPromotion {
            tag: "bright_room".into(),
            weight: 1.0,
        }];

        let error =
            resolve_forced_promotion_rows(&[selected, unselected], None, &[0], Some(&forced))
                .expect_err("every non-dynamic tagged light must resolve");
        assert!(
            error.to_string().contains("static map light 1")
                && error
                    .to_string()
                    .contains("did not select for entity shadows"),
            "capture must name the unselected light: {error:#}",
        );
    }

    fn pinned(row: CapturePromotionRow, weight: f32, tag: &str) -> CapturePromotionPin {
        CapturePromotionPin {
            row,
            weight,
            tag: tag.into(),
        }
    }

    // One tag may name several promotable lights of either kind; every one
    // pins, and each pin carries the tag so a renderer failure names it.
    #[test]
    fn force_promotion_pins_every_animated_and_selected_static_light_a_tag_names() {
        let mut first_static = test_light(false, 2.0);
        first_static.tags = vec!["bright_room".into()];
        let mut alarm = test_light(false, 1.0);
        alarm.tags = vec!["bright_room".into()];
        alarm.animated_slot = Some(7);
        let mut second_static = test_light(false, 2.0);
        second_static.tags = vec!["bright_room".into()];
        let section = postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection {
            affinity_factor: 4,
            affinity_dims: [0; 3],
            tile_dimension: 6,
            tile_border: 1,
            animation_descriptor_indices: vec![7],
            valid_probe_masks: Vec::new(),
            cell_levels: Vec::new(),
            affinity_offsets: vec![0],
            affinity_lights: vec![0],
            delta_subblocks: Vec::new(),
        };
        let forced = [ForcedPromotion {
            tag: "bright_room".into(),
            weight: 1.0,
        }];

        // Map lights 0 and 2 are selected, at selection indices 0 and 1.
        assert_eq!(
            resolve_forced_promotion_rows(
                &[first_static, alarm, second_static],
                Some(&section),
                &[0, 2],
                Some(&forced),
            )
            .expect("every light the tag names is promotable"),
            vec![
                pinned(CapturePromotionRow::SelectedStatic(0), 1.0, "bright_room"),
                pinned(CapturePromotionRow::SelectedStatic(1), 1.0, "bright_room"),
                pinned(CapturePromotionRow::AnimatedBaked(0), 1.0, "bright_room"),
            ],
        );
    }

    // Two tags on one light that pin it to different weights leave no single
    // `w` to render; resolution must refuse rather than pick one.
    #[test]
    fn force_promotion_rejects_two_tags_pinning_one_static_light_to_different_weights() {
        let mut doorway = test_light(false, 2.0);
        doorway.tags = vec!["doorway_light".into(), "bright_room".into()];
        let forced = [
            ForcedPromotion {
                tag: "doorway_light".into(),
                weight: 0.0,
            },
            ForcedPromotion {
                tag: "bright_room".into(),
                weight: 1.0,
            },
        ];

        let error = resolve_forced_promotion_rows(&[doorway], None, &[0], Some(&forced))
            .expect_err("one row cannot hold two pinned weights");
        let message = error.to_string();
        assert!(
            message.contains("tag `bright_room`")
                && message.contains("conflicting weights")
                && message.contains("tag `doorway_light` already pins it to 0"),
            "the failure must name both tags: {error:#}",
        );
    }

    #[test]
    fn force_promotion_rejects_a_tag_matching_only_dynamic_lights() {
        let mut dynamic = test_light(true, 1.0);
        dynamic.tags = vec!["muzzle".into()];
        let forced = [ForcedPromotion {
            tag: "muzzle".into(),
            weight: 1.0,
        }];

        let error = resolve_forced_promotion_rows(&[dynamic], None, &[], Some(&forced))
            .expect_err("a dynamic-only tag has nothing to promote");
        assert!(
            error
                .to_string()
                .contains("does not match an animated baked or compiler-selected static map light"),
            "{error:#}",
        );
    }

    // Regression: standing up the promotion bridge from the full authored
    // light list restored dynamic-tier lighting to static-only captures.
    #[test]
    fn forced_promotion_bridge_input_remains_static_only_with_mixed_authored_lights() {
        let mut dynamic = test_light(true, 19.0);
        dynamic.animated_slot = Some(3);
        let mut animated_baked = test_light(false, 4.0);
        animated_baked.animated_slot = Some(7);
        let (capture_lights, capture_influences, _) = capture_static_lights_and_shadow_selection(
            &[dynamic, animated_baked.clone()],
            &[],
            &[],
        );

        let mut registry = EntityRegistry::new();
        let mut bridge = LightBridge::new();
        bridge.populate_from_level_with_influences(
            &capture_lights,
            &capture_influences,
            &[],
            &mut registry,
            0,
        );
        bridge.set_animated_baked_promotion_roster(&[7]);
        let update = bridge
            .update(&mut registry, 0.0, 1.0)
            .expect("the animated-baked tail must be emitted");

        assert!(
            update.effective_brightness.is_empty(),
            "capture promotion must not recreate an authored dynamic prefix",
        );
        assert_eq!(
            update.lights_bytes,
            postretro_lighting::pack_light(&animated_baked),
            "the renderer handoff contains only the raw section-45 tail record",
        );
    }

    #[test]
    fn forced_active_descriptor_uses_shared_active_without_animation_layout() {
        let descriptor = forced_active_animation_descriptor([4.0, 0.5, 0.25]);
        assert_eq!(
            f32::from_ne_bytes(descriptor[0..4].try_into().unwrap()),
            1.0
        );
        assert_eq!(
            u32::from_ne_bytes(descriptor[12..16].try_into().unwrap()),
            0,
            "the authored instant has no brightness curve samples"
        );
        assert_eq!(
            f32::from_ne_bytes(descriptor[16..20].try_into().unwrap()),
            4.0
        );
        assert_eq!(
            f32::from_ne_bytes(descriptor[20..24].try_into().unwrap()),
            0.5
        );
        assert_eq!(
            f32::from_ne_bytes(descriptor[24..28].try_into().unwrap()),
            0.25
        );
        assert_eq!(
            u32::from_ne_bytes(descriptor[32..36].try_into().unwrap()),
            0,
            "the authored instant has no color curve samples"
        );
        assert_eq!(
            u32::from_ne_bytes(descriptor[36..40].try_into().unwrap()),
            1
        );
    }

    #[test]
    fn capture_mesh_models_rejects_absent_or_empty_authored_prop_model() {
        // Regression: built-in dispatch kept invalid props, then capture silently
        // skipped their empty model handles and reported a successful image.
        for model in [None, Some("")] {
            let mut world = capture_receiver_test_world();
            world.map_entities[0].key_values = model
                .map(|model| vec![("model".to_string(), model.to_string())])
                .unwrap_or_default();
            let registry = spawn_capture_receiver_registry(&world)
                .expect("built-in dispatch retains the invalid prop for capture validation");
            assert_eq!(registry.iter_with_kind(ComponentKind::Mesh).count(), 1);
            let error = capture_mesh_models(&registry).expect_err("empty models must fail capture");
            assert!(error.to_string().contains("prop_mesh"));
            assert!(error.to_string().contains("absent or empty `model`"));
        }
    }

    #[test]
    fn capture_mesh_models_accepts_no_props_and_other_builtin_entities() {
        use postretro_level_format::map_entity::MapEntityRecord;

        let mut world = capture_receiver_test_world();
        world.map_entities.clear();
        let registry = spawn_capture_receiver_registry(&world).expect("no-prop map must spawn");
        assert!(capture_mesh_models(&registry).unwrap().is_empty());

        world.map_entities = vec![MapEntityRecord {
            classname: "billboard_emitter".into(),
            ..Default::default()
        }];
        let registry = spawn_capture_receiver_registry(&world).expect("emitter map must spawn");
        assert_eq!(
            registry
                .iter_with_kind(ComponentKind::BillboardEmitter)
                .count(),
            1
        );
        assert!(capture_mesh_models(&registry).unwrap().is_empty());
    }

    // Regression: spawner-test's prop stands on its floor, origin at z 0, as the
    // model contract places it. prl-build splits that floor on a downward-facing
    // plane, so the bare origin ties into the solid beneath and the capture drew
    // an empty floor. The prop must draw even when every open cell is visible.
    #[test]
    fn spawner_prop_standing_on_its_floor_draws_in_capture() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let out = tempfile::tempdir().unwrap();
        let prl = out.path().join("spawner-test.prl");
        fs::write(
            &prl,
            crate::startup::teleporters_surface_tests::run_prl_build_on(
                &workspace.join("content/dev/maps/spawner-test.map"),
                &[],
            ),
        )
        .expect("write the compiled PRL");
        let world = postretro_level_loader::load_prl(prl.to_str().unwrap())
            .expect("compiled spawner-test loads");
        let origin = world
            .map_entities
            .iter()
            .find(|entity| entity.classname == "prop_mesh")
            .map(|prop| Vec3::from(prop.origin))
            .expect("spawner-test places a prop_mesh");
        assert!(
            world.cells[world.locate_cell(origin)].is_solid,
            "fixture: the prop's bare origin ties into the solid beneath its floor"
        );
        let open_cells: Vec<u32> = (0..world.cells.len() as u32)
            .filter(|&cell| !world.cells[cell as usize].is_solid)
            .collect();

        let registry = spawn_capture_receiver_registry(&world).expect("spawner-test spawns");
        let mut mesh_collector = MeshRenderCollector::new();
        collect_capture_receiver_draws(
            &registry,
            &world,
            &VisibleCells::Culled(open_cells),
            origin + Vec3::new(2.0, 1.6, 0.0),
            &mut KinematicMoverRenderCollector::new(),
            &mut mesh_collector,
            &mut crate::ghost_links::GhostLinks::default(),
            &mut crate::scripting_systems::ghost_render::GhostRenderCollector::new(),
            &mut crate::scripting_systems::mover_ghost_render::MoverGhostRenderCollector::new(),
        );
        assert!(
            mesh_collector.instances().iter().any(|instance| {
                instance.forward_visible
                    && instance
                        .transform
                        .w_axis
                        .truncate()
                        .abs_diff_eq(origin, 1e-5)
            }),
            "the prop standing on the floor draws at its authored origin"
        );
    }

    #[test]
    fn capture_receiver_draws_come_from_vm_free_spawned_registry_collectors() {
        let world = capture_receiver_test_world();
        let registry = spawn_capture_receiver_registry(&world)
            .expect("valid capture receiver fixture must spawn without scripts");

        assert_eq!(
            registry
                .iter_with_kind(ComponentKind::KinematicMover)
                .count(),
            1,
            "the loaded mover must enter the capture registry"
        );
        let mesh_models: Vec<_> = registry
            .iter_with_kind(ComponentKind::Mesh)
            .filter_map(|(_id, value)| match value {
                ComponentValue::Mesh(mesh) => Some(mesh.model.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            mesh_models,
            ["models/capture-prop.gltf"],
            "the prop_mesh record must be converted and routed through built-in dispatch"
        );
        assert_eq!(
            capture_mesh_models(&registry).unwrap(),
            ["models/capture-prop.gltf"]
        );

        let mut mover_collector = KinematicMoverRenderCollector::new();
        let mut mesh_collector = MeshRenderCollector::new();
        collect_capture_receiver_draws(
            &registry,
            &world,
            &VisibleCells::DrawAll,
            Vec3::ZERO,
            &mut mover_collector,
            &mut mesh_collector,
            &mut crate::ghost_links::GhostLinks::default(),
            &mut crate::scripting_systems::ghost_render::GhostRenderCollector::new(),
            &mut crate::scripting_systems::mover_ghost_render::MoverGhostRenderCollector::new(),
        );

        assert_eq!(mover_collector.instances().len(), 1);
        assert_eq!(mover_collector.shadow_instances().len(), 1);
        assert_eq!(mover_collector.occluder_aabbs().len(), 1);
        let occluder = mover_collector.occluder_aabbs()[0];
        assert_eq!(
            occluder.mover_id,
            mover_collector.shadow_instances()[0].mover_id
        );
        assert!(
            occluder
                .world_aabb
                .min
                .abs_diff_eq(Vec3::new(1.0, 2.0, 3.0), 1.0e-6)
        );
        assert!(
            occluder
                .world_aabb
                .max
                .abs_diff_eq(Vec3::new(2.0, 3.0, 3.0), 1.0e-6)
        );
        assert_eq!(mesh_collector.instances().len(), 1);
        assert_eq!(
            mover_collector.instances()[0].transform.w_axis.truncate(),
            Vec3::new(1.0, 2.0, 3.0),
            "the spawned mover is collected at its authored rest transform"
        );
        assert_eq!(
            mesh_collector.instances()[0].transform.w_axis.truncate(),
            Vec3::new(4.0, 5.0, 6.0),
            "the dispatched prop_mesh is collected at its authored rest transform"
        );
    }

    // Regression: capture collected with no model boxes, so a prop whose feet
    // stand in a hidden cell was missing from a still that play would draw.
    #[test]
    fn capture_draws_a_prop_by_any_cell_its_box_reaches() {
        use postretro_level_loader::{CellLocatorChild, CellLocatorNodeData};
        let mut world = capture_receiver_test_world();
        // The prop's feet, at y 5, stand in cell 1; its head, above y 6, is in cell 0.
        world.cells.push(world.cells[0].clone());
        world.cell_locator_nodes = vec![CellLocatorNodeData {
            plane_normal: Vec3::Y,
            plane_distance: 6.0,
            front: CellLocatorChild::Cell(0),
            back: CellLocatorChild::Cell(1),
        }];
        world.cell_locator_root = CellLocatorChild::Node(0);
        let registry = spawn_capture_receiver_registry(&world)
            .expect("valid capture receiver fixture must spawn without scripts");
        let mut clip_tables = crate::scripting_systems::mesh_anim::MeshClipTables::new();
        clip_tables.insert_with_bounds(
            "models/capture-prop.gltf".to_string().into(),
            &[],
            postretro_render_data::cone_frustum::Aabb {
                min: Vec3::new(-0.3, 0.0, -0.3),
                max: Vec3::new(0.3, 1.8, 0.3),
            },
        );
        let seen = VisibleCells::Culled(vec![0]);

        let mut mesh_collector = MeshRenderCollector::new();
        collect_capture_receiver_draws_with_mirror(
            &registry,
            &world,
            CaptureCullViews {
                main: &seen,
                drawn: &seen,
                mirror: None,
            },
            Vec3::ZERO,
            &mut KinematicMoverRenderCollector::new(),
            &mut mesh_collector,
            &mut crate::ghost_links::GhostLinks::default(),
            &mut crate::scripting_systems::ghost_render::GhostRenderCollector::new(),
            &mut crate::scripting_systems::mover_ghost_render::MoverGhostRenderCollector::new(),
            &clip_tables,
            &mut Default::default(),
            &crate::model_glow::ModelGlow::default(),
        );

        let drawn = mesh_collector.instances();
        assert_eq!(drawn.len(), 1, "its head is in view");
        assert!(drawn[0].forward_visible);
    }

    // With the planar mirror drawing, a mover in a cell only the mirror draws
    // (the main view draws nothing here) still records for the beauty pass,
    // while the mover ghost cull reads the main view's cells alone.
    #[test]
    fn capture_receiver_draws_admit_movers_by_drawn_cells_and_cull_ghosts_by_main_view() {
        let world = capture_receiver_test_world();
        let registry = spawn_capture_receiver_registry(&world)
            .expect("valid capture receiver fixture must spawn without scripts");
        let main = VisibleCells::Culled(Vec::new());
        let drawn = VisibleCells::Culled(vec![0]);

        let mut mover_collector = KinematicMoverRenderCollector::new();
        collect_capture_receiver_draws_with_mirror(
            &registry,
            &world,
            CaptureCullViews {
                main: &main,
                drawn: &drawn,
                mirror: None,
            },
            Vec3::ZERO,
            &mut mover_collector,
            &mut MeshRenderCollector::new(),
            &mut crate::ghost_links::GhostLinks::default(),
            &mut crate::scripting_systems::ghost_render::GhostRenderCollector::new(),
            &mut crate::scripting_systems::mover_ghost_render::MoverGhostRenderCollector::new(),
            &Default::default(),
            &mut Default::default(),
            &crate::model_glow::ModelGlow::default(),
        );

        assert_eq!(
            mover_collector.instances().len(),
            1,
            "the mirror's drawn cell admits the mover's beauty draw"
        );
        let instance = &mover_collector.instances()[0];
        let (mover_id, rest) = (instance.mover_id, instance.transform);
        assert!(
            !mover_collector.visible_at(&world, &main, mover_id, rest),
            "a ghost of the mover culls against the main view's cells, never the drawn set"
        );
    }

    fn test_light(is_dynamic: bool, intensity: f32) -> postretro_level_loader::MapLight {
        postretro_level_loader::MapLight {
            origin: [0.0; 3],
            light_type: postretro_level_loader::LightType::Point,
            intensity,
            color: [1.0; 3],
            falloff_model: postretro_level_loader::FalloffModel::Linear,
            falloff_range: 8.0,
            cone_angle_inner: 0.0,
            cone_angle_outer: 0.0,
            cone_direction: [0.0, 0.0, -1.0],
            is_dynamic,
            casts_entity_shadows: false,
            animated_slot: None,
            tags: Vec::new(),
            cell_index: 0,
            shadow_type: postretro_level_loader::ShadowType::StaticLightMap,
        }
    }

    fn capture_receiver_test_world() -> postretro_level_loader::LevelWorld {
        use postretro_level_format::geometry::Vertex;
        use postretro_level_format::map_entity::MapEntityRecord;
        use postretro_level_loader::{
            CellData, CellLocatorChild, KinematicGeometry, LoadedKinematicMover, LoadedPathNode,
        };

        let mut world = postretro_level_loader::LevelWorld::new_visibility_only(
            vec![CellData {
                bounds_min: Vec3::splat(-1_000.0),
                bounds_max: Vec3::splat(1_000.0),
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
                is_solid: false,
                is_exterior: false,
                is_drawable: false,
            }],
            Vec::new(),
            CellLocatorChild::Cell(0),
            Vec::new(),
            Vec::new(),
            false,
        )
        .expect("single-cell capture receiver fixture must be valid");
        world.kinematic_geometry = KinematicGeometry {
            movers: vec![LoadedKinematicMover {
                mover_id: 17,
                name: "capture-lift".to_string(),
                tags: Vec::new(),
                origin: Vec3::new(1.0, 2.0, 3.0),
                nodes: vec![
                    LoadedPathNode {
                        name: "a".to_string(),
                        origin: Vec3::new(1.0, 2.0, 3.0),
                    },
                    LoadedPathNode {
                        name: "b".to_string(),
                        origin: Vec3::new(2.0, 2.0, 3.0),
                    },
                ],
                speed_mps: 1.0,
                wait_ms: 0.0,
                move_mode: 1,
                start_on_spawn: false,
                vertices: vec![
                    Vertex::new(
                        [0.0, 0.0, 0.0],
                        [0.0, 0.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                    Vertex::new(
                        [1.0, 0.0, 0.0],
                        [1.0, 0.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                    Vertex::new(
                        [0.0, 1.0, 0.0],
                        [0.0, 1.0],
                        [0.0, 1.0, 0.0],
                        [1.0, 0.0, 0.0],
                        true,
                        [0.0, 0.0],
                        0,
                    ),
                ],
                indices: vec![0, 1, 2],
                face_meta: Vec::new(),
                spin_axis: Vec3::ZERO,
                spin_speed_deg_s: 0.0,
                spin_accel_deg_s2: 0.0,
                carry_yaw: false,
                block_policy: "displace".to_string(),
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
            }],
        };
        world.map_entities = vec![MapEntityRecord {
            classname: "prop_mesh".to_string(),
            origin: [4.0, 5.0, 6.0],
            key_values: vec![("model".to_string(), "models/capture-prop.gltf".to_string())],
            ..Default::default()
        }];
        world
    }

    fn assert_mat4_approx_eq(actual: Mat4, expected: Mat4, epsilon: f32) {
        for (actual, expected) in actual
            .to_cols_array()
            .into_iter()
            .zip(expected.to_cols_array())
        {
            assert!(
                (actual - expected).abs() <= epsilon,
                "matrix values differ: {actual} != {expected}"
            );
        }
    }
}
