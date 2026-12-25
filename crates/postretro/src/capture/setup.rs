//! Capture-only scene setup: light overrides, reflection settings, static camera, level handoff.
//! See: context/lib/rendering_pipeline.md §7.8

use std::collections::{BTreeMap, HashSet};
use std::mem::size_of;

use anyhow::{Context, Result, anyhow, bail};
#[cfg(test)]
use glam::Mat4;
use glam::Vec3;
use postretro_entities::ComponentKind;
use postretro_entities::EntityRegistry;
use postretro_entities::components::light::{FalloffKind, LightComponent, LightKind};
use postretro_level_format::mover_probe_channel::{MoverLightNamespace, MoverProbeChannelSection};
use postretro_render_cpu::surface_depth::{SurfaceDepthQuality, SurfaceDepthTier};

use super::scene::{CaptureScene, ForcedAnimLight, ForcedPromotion};
use super::view::CameraPose;
use crate::camera;
use crate::render::{
    CapturePromotionPin, CapturePromotionRow, LevelGeometry, Renderer, level_world_to_geometry,
};
use crate::scripting_systems::light_bridge::LightBridge;

/// Two tags pinning one promotion row agree when their authored decimal weights
/// match after f32 parsing; anything wider is a conflicting pin.
const SAME_PIN_WEIGHT_EPSILON: f32 = 1.0e-6;

/// Seed capture-only authored active states after the level install has restored
/// the baked descriptor mirror. `capture_frame_indirect` flushes these writes
/// in its first `update_per_frame_uniforms` call.
pub(super) fn install_forced_active_animation_descriptors(
    renderer: &mut Renderer,
    lights: &[postretro_level_loader::MapLight],
    forced_lights: Option<&[ForcedAnimLight]>,
) -> Result<Vec<(u32, [f32; 3])>> {
    let writes = resolve_forced_active_animation_slots(lights, forced_lights)?;
    validate_forced_animation_slot_bounds(&writes, renderer.animated_compose_descriptor_count())?;
    for &(slot, radiance) in &writes {
        renderer
            .write_animated_compose_descriptor(slot, &forced_active_animation_descriptor(radiance));
    }
    Ok(writes)
}

/// Capture normally remains the v1, delta-only path. A forced promoted still
/// is the one exception: materialize the same bridge tail windowed gameplay
/// emits, then let the renderer pin the already-assigned row's `w`. This keeps
/// the capture VM-free and single-instant while exercising the real forward
/// descriptor, rest cone, slot, and depth-cache seams. The bridge still starts
/// from capture's compact static-only list; the raw section-45 roster supplies
/// promotion identity without restoring the authored dynamic tier.
pub(super) fn install_capture_animated_promotion_bridge(
    renderer: &mut Renderer,
    world: &postretro_level_loader::LevelWorld,
    capture_lights: &[postretro_level_loader::MapLight],
    capture_light_influences: &[postretro_render_data::influence::LightInfluence],
    registry: &mut EntityRegistry,
    forced_active_writes: &[(u32, [f32; 3])],
) -> Result<()> {
    if capture_lights.iter().any(|light| light.is_dynamic) {
        bail!("capture promotion bridge requires the static-only capture light list");
    }
    let baked_descriptors = world.animation_descriptors();
    let roster = world.animated_direct_descriptor_indices();
    let mut bridge = LightBridge::new();
    bridge.populate_from_level_with_influences(
        capture_lights,
        capture_light_influences,
        baked_descriptors,
        registry,
        (renderer.scripted_sample_byte_offset() / size_of::<f32>()) as u32,
    );
    bridge.set_animated_baked_promotion_roster(roster);
    apply_forced_active_capture_light_components(registry, forced_active_writes)?;
    let update = bridge
        .update(registry, 0.0, 1.0)
        .ok_or_else(|| anyhow!("capture promotion needs at least one map light"))?;
    if !update.has_dirty_data {
        bail!("capture promotion bridge did not emit its animated forward tail");
    }
    if !renderer.upload_light_bridge_snapshot(
        update.lights_bytes,
        update.influence_bytes,
        update.descriptor_bytes,
        update.samples_bytes,
        update.effective_brightness,
        update.animated_window_brightness,
        update.compose_descriptor_writes,
    ) {
        bail!("capture promotion light snapshot exceeds renderer capacity");
    }
    Ok(())
}

/// Capture retains `level_world_to_geometry`'s legacy-or-streaming SH storage
/// selection and replaces only the static light-related slices.
pub(super) fn capture_level_geometry<'a>(
    world: &'a postretro_level_loader::LevelWorld,
    texture_materials: &'a [postretro_render_data::material::TextureMaterial],
    static_lights: &'a [postretro_level_loader::MapLight],
    static_light_influences: &'a [postretro_render_data::influence::LightInfluence],
    static_entity_shadow_lights: &'a [u32],
    mover_probe_channel: Option<&'a MoverProbeChannelSection>,
) -> LevelGeometry<'a> {
    LevelGeometry {
        lights: static_lights,
        light_influences: static_light_influences,
        entity_shadow_lights: static_entity_shadow_lights,
        mover_probe_channel,
        ..level_world_to_geometry(world, texture_materials)
    }
}

/// Id 57 with its namespace-0 light indices moved into the same compact
/// static-light index space as [`capture_static_lights_and_shadow_selection`]'s
/// selection, so a record still finds its light's selection slot. The remap
/// keeps static-light order, so records stay ascending within each cell.
pub(super) fn capture_mover_probe_channel(
    lights: &[postretro_level_loader::MapLight],
    section: Option<&MoverProbeChannelSection>,
) -> Option<MoverProbeChannelSection> {
    let mut section = section?.clone();
    let global_to_static = global_to_static_lights(lights);
    for record in &mut section.direct_records {
        if record.namespace == MoverLightNamespace::StaticLight {
            record.light_index = global_to_static
                .get(record.light_index as usize)
                .copied()
                .unwrap_or(u32::MAX);
        }
    }
    Some(section)
}

/// Global light index → compact static-light index; `u32::MAX` for a
/// dynamic light.
fn global_to_static_lights(lights: &[postretro_level_loader::MapLight]) -> Vec<u32> {
    let mut next = 0;
    lights
        .iter()
        .map(|light| {
            if light.is_dynamic {
                u32::MAX
            } else {
                next += 1;
                next - 1
            }
        })
        .collect()
}

/// The existing `force_active` descriptor only owns Pass B. When a forced
/// still also promotes, update the bridge-owned light so the forward term uses
/// identical radiance. The bridge then writes the same 48-byte compose
/// descriptor, proving a forced `w=0` scene remains byte-identical to v1.
fn apply_forced_active_capture_light_components(
    registry: &mut EntityRegistry,
    forced_active_writes: &[(u32, [f32; 3])],
) -> Result<()> {
    let forced_by_slot: BTreeMap<_, _> = forced_active_writes.iter().copied().collect();
    if forced_by_slot.is_empty() {
        return Ok(());
    }
    let light_ids: Vec<_> = registry
        .iter_with_kind(ComponentKind::Light)
        .map(|(id, _)| id)
        .collect();
    for id in light_ids {
        let mut component = registry
            .get_component::<LightComponent>(id)
            .with_context(|| format!("read capture light component {id:?}"))?
            .clone();
        let Some(&radiance) = component
            .animated_slot
            .and_then(|slot| forced_by_slot.get(&slot))
        else {
            continue;
        };
        component.color = radiance;
        component.intensity = 1.0;
        component.animation = None;
        registry
            .set_component(id, component)
            .with_context(|| format!("write forced capture light component {id:?}"))?;
    }
    Ok(())
}

/// Validate the complete batch before any write. The installed renderer count
/// is authoritative: an unusable SH section can leave only a dummy buffer.
pub(super) fn validate_forced_animation_slot_bounds(
    writes: &[(u32, [f32; 3])],
    descriptor_count: u32,
) -> Result<()> {
    for &(slot, _) in writes {
        if slot >= descriptor_count {
            bail!(
                "force_active animated slot {slot} is outside the installed descriptor count {descriptor_count}"
            );
        }
    }
    Ok(())
}

/// Resolve authored tags against the complete map-light list. Capture's
/// static-only forward-light filter has a compacted index space, while
/// `animated_slot` names the independently indexed SH compose descriptor.
pub(super) fn resolve_forced_active_animation_slots(
    lights: &[postretro_level_loader::MapLight],
    forced_lights: Option<&[ForcedAnimLight]>,
) -> Result<Vec<(u32, [f32; 3])>> {
    let Some(forced_lights) = forced_lights else {
        return Ok(Vec::new());
    };

    // Keying writes by slot both deduplicates multi-light tag matches and gives
    // the renderer a stable write order independent of `world.lights` order.
    let mut slot_radiance = BTreeMap::new();
    for forced in forced_lights {
        let mut tag_found = false;
        let mut animated_slot_found = false;
        for light in lights {
            if !light.tags.iter().any(|tag| tag == &forced.tag) {
                continue;
            }
            tag_found = true;
            let Some(slot) = light.animated_slot else {
                continue;
            };
            animated_slot_found = true;
            match slot_radiance.entry(slot) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(forced.radiance);
                }
                std::collections::btree_map::Entry::Occupied(entry)
                    if *entry.get() == forced.radiance => {}
                std::collections::btree_map::Entry::Occupied(_) => {
                    bail!(
                        "force_active tag `{}` resolves to an animated descriptor with conflicting radiance",
                        forced.tag
                    );
                }
            }
        }
        if !tag_found {
            bail!(
                "force_active tag `{}` does not match a map light",
                forced.tag
            );
        }
        if !animated_slot_found {
            bail!(
                "force_active tag `{}` does not match an animated map light",
                forced.tag
            );
        }
    }

    Ok(slot_radiance.into_iter().collect())
}

/// Resolve capture promotion tags into renderer promotion rows. A tag may name
/// section-45 animated baked lights, compiler-selected static lights, or both;
/// every non-dynamic light it matches must resolve, so no tagged light is
/// silently left unpinned.
///
/// Animated lights resolve through the section-45 raw roster. A
/// `MapLight::animated_slot` is only the compose-descriptor lookup key; the
/// renderer's promotion state is keyed by the roster position, so never pass
/// the slot itself to the capture override. Duplicate slots use the runtime
/// bridge's first-static-light identity. Static lights resolve to their
/// position in `EntityShadowLights`, the renderer's selection index. Each row
/// carries the first tag that named it, so a renderer failure names the tag.
#[cfg(test)]
pub(super) fn resolve_forced_promotion_rows(
    lights: &[postretro_level_loader::MapLight],
    section: Option<
        &postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection,
    >,
    entity_shadow_lights: &[u32],
    forced_promotions: Option<&[ForcedPromotion]>,
) -> Result<Vec<CapturePromotionPin>> {
    let (descriptor_indices, affinity_lights) = section
        .map(|section| {
            (
                section.animation_descriptor_indices.as_slice(),
                section.affinity_lights.as_slice(),
            )
        })
        .unwrap_or((&[], &[]));
    resolve_forced_promotion_rows_from_metadata(
        lights,
        descriptor_indices,
        affinity_lights,
        entity_shadow_lights,
        forced_promotions,
    )
}

/// Streaming-compatible promotion lookup. The id-45 descriptor roster and
/// CSR light indices are retained metadata; its f16 tile payload is not needed
/// to resolve a capture override row.
pub(super) fn resolve_forced_promotion_rows_from_metadata(
    lights: &[postretro_level_loader::MapLight],
    animation_descriptor_indices: &[u32],
    affinity_lights: &[u32],
    entity_shadow_lights: &[u32],
    forced_promotions: Option<&[ForcedPromotion]>,
) -> Result<Vec<CapturePromotionPin>> {
    let Some(forced_promotions) = forced_promotions else {
        return Ok(Vec::new());
    };
    if forced_promotions.is_empty() {
        return Ok(Vec::new());
    }
    let delta_rows: HashSet<u32> = affinity_lights.iter().copied().collect();

    let first_static_light_for_slot = |slot: u32| {
        lights
            .iter()
            .enumerate()
            .find(|(_, light)| !light.is_dynamic && light.animated_slot == Some(slot))
    };

    let mut rows = BTreeMap::new();
    let mut pin = |row: CapturePromotionRow, forced: &ForcedPromotion| -> Result<()> {
        match rows.entry(row) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert((forced.weight, forced.tag.clone()));
            }
            std::collections::btree_map::Entry::Occupied(entry)
                if (entry.get().0 - forced.weight).abs() <= SAME_PIN_WEIGHT_EPSILON => {}
            std::collections::btree_map::Entry::Occupied(entry) => {
                bail!(
                    "force_promotion tag `{}` resolves to a promotion row with conflicting weights (tag `{}` already pins it to {})",
                    forced.tag,
                    entry.get().1,
                    entry.get().0
                );
            }
        }
        Ok(())
    };
    for forced in forced_promotions {
        let mut tag_found = false;
        let mut animated_light_found = false;
        let mut static_light_found = false;
        let mut roster_row_found = false;
        for (light_index, light) in lights.iter().enumerate() {
            if !light.tags.iter().any(|tag| tag == &forced.tag) {
                continue;
            }
            tag_found = true;
            if light.is_dynamic {
                continue;
            }
            let Some(slot) = light.animated_slot else {
                static_light_found = true;
                let selection_index = entity_shadow_lights
                    .iter()
                    .position(|&selected| selected as usize == light_index)
                    .ok_or_else(|| {
                        anyhow!(
                            "force_promotion tag `{}` matches static map light {light_index}, which the compiler did not select for entity shadows (no EntityShadowLights row), so it can never promote",
                            forced.tag
                        )
                    })?;
                pin(CapturePromotionRow::SelectedStatic(selection_index), forced)?;
                continue;
            };
            animated_light_found = true;
            let Some((runtime_light_index, _)) = first_static_light_for_slot(slot) else {
                continue;
            };
            if runtime_light_index != light_index {
                bail!(
                    "force_promotion tag `{}` matches duplicate animated slot {slot} at map-light index {light_index}, but runtime section-45 identity resolves to the first static map light at index {runtime_light_index}",
                    forced.tag
                );
            }
        }
        if !tag_found {
            bail!(
                "force_promotion tag `{}` does not match a map light",
                forced.tag
            );
        }
        if !animated_light_found && !static_light_found {
            bail!(
                "force_promotion tag `{}` does not match an animated baked or compiler-selected static map light",
                forced.tag
            );
        }
        if !animated_light_found {
            continue;
        }

        // Resolve each raw row through the same first-static descriptor-slot
        // join used by the runtime bridge and renderer candidate roster.
        for (animated_baked_index, &descriptor_index) in
            animation_descriptor_indices.iter().enumerate()
        {
            let Some((_, runtime_light)) = first_static_light_for_slot(descriptor_index) else {
                continue;
            };
            if !runtime_light.tags.iter().any(|tag| tag == &forced.tag) {
                continue;
            }
            roster_row_found = true;
            if !delta_rows.contains(&(animated_baked_index as u32)) {
                bail!(
                    "force_promotion tag `{}` resolves to section-45 AnimatedBakedLights row {animated_baked_index}, but that row has no affinity/direct delta and is not promotion-eligible",
                    forced.tag
                );
            }
            pin(
                CapturePromotionRow::AnimatedBaked(animated_baked_index),
                forced,
            )?;
        }
        if !roster_row_found {
            bail!(
                "force_promotion tag `{}` has no section-45 AnimatedBakedLights row",
                forced.tag
            );
        }
    }
    Ok(rows
        .into_iter()
        .map(|(row, (weight, tag))| CapturePromotionPin { row, weight, tag })
        .collect())
}

/// Build the active/no-curve compose descriptor through the shared descriptor
/// packer. With `animation: None` and `active_without_animation: true`, the
/// radiance lands in `base_color` and `color_count` remains zero.
pub(super) fn forced_active_animation_descriptor(
    radiance: [f32; 3],
) -> [u8; postretro_render_cpu::sh_volume::ANIMATION_DESCRIPTOR_SIZE] {
    let component = LightComponent {
        origin: [0.0; 3],
        light_type: LightKind::Point,
        intensity: 1.0,
        color: radiance,
        falloff_model: FalloffKind::Linear,
        falloff_range: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        is_dynamic: false,
        animated_slot: None,
        follow_transform: false,
        carrier: None,
        animation: None,
        follow_glow: false,
    };
    crate::scripting_systems::light_bridge::pack_animation_descriptor(
        &component, 0, 0, radiance, true, None,
    )
}

/// Preserve capture's static-only light input while translating global PRL
/// selection indices into the same compact static-light index space. Keep one
/// output selection entry per input entry so promoted records stay aligned.
/// The static list keeps the `!is_dynamic` order, so id-42 face owners, which
/// name compact static spec-light indices, still name the same lights.
pub(super) fn capture_static_lights_and_shadow_selection(
    lights: &[postretro_level_loader::MapLight],
    influences: &[postretro_render_data::influence::LightInfluence],
    entity_shadow_lights: &[u32],
) -> (
    Vec<postretro_level_loader::MapLight>,
    Vec<postretro_render_data::influence::LightInfluence>,
    Vec<u32>,
) {
    let global_to_static = global_to_static_lights(lights);
    let mut static_lights = Vec::with_capacity(lights.len());
    let mut static_influences = Vec::with_capacity(lights.len());
    for (global_index, light) in lights.iter().enumerate() {
        if light.is_dynamic {
            continue;
        }
        static_lights.push(light.clone());
        static_influences.push(influences.get(global_index).cloned().unwrap_or(
            postretro_render_data::influence::LightInfluence {
                center: glam::Vec3::ZERO,
                radius: f32::MAX,
            },
        ));
    }

    let static_entity_shadow_lights = entity_shadow_lights
        .iter()
        .map(|&global_index| {
            global_to_static
                .get(global_index as usize)
                .copied()
                .unwrap_or(u32::MAX)
        })
        .collect();

    (
        static_lights,
        static_influences,
        static_entity_shadow_lights,
    )
}

/// The capture's texture table: the same derivation a level load runs, so a
/// capture binds the baked glow strength (id 60) and class (id 64) the game
/// binds.
pub(super) fn derive_texture_materials(
    world: &postretro_level_loader::LevelWorld,
) -> Vec<postretro_render_data::material::TextureMaterial> {
    crate::level_load::level_texture_materials(
        &world.texture_names,
        &world.emissive,
        &world.surface_classes,
    )
}

/// The static capture camera's view-projection; see [`capture_camera`].
#[cfg(test)]
pub(super) fn capture_view_projection(camera: &CameraPose, width: u32, height: u32) -> Mat4 {
    capture_camera(camera, width, height).view_projection
}

/// Build the static capture camera directly so the scene's independently
/// authored FOV is honored rather than adding a transient presentation offset.
/// Its view matrix feeds the planar mirror, as the play frame's does.
pub(crate) fn capture_camera(
    camera: &CameraPose,
    width: u32,
    height: u32,
) -> crate::camera::RenderCamera {
    capture_camera_at(
        Vec3::from_array(camera.position),
        camera.yaw_deg.to_radians(),
        camera.pitch_deg.to_radians(),
        camera.fov_deg.to_radians(),
        [width, height],
    )
}

/// [`capture_camera`] for a pose the engine holds: angles and horizontal field
/// of view in radians, `pitch` short of vertical.
pub(crate) fn capture_camera_at(
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    hfov: f32,
    [width, height]: [u32; 2],
) -> crate::camera::RenderCamera {
    let aspect = width as f32 / height as f32;
    let vfov = 2.0 * ((hfov / 2.0).tan() / aspect).atan();
    let look_dir = Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let view_matrix = glam::camera::rh::view::look_at_mat4(eye, eye + look_dir, Vec3::Y);
    crate::camera::RenderCamera {
        eye_position: eye,
        forward: look_dir,
        view_matrix,
        view_projection: glam::camera::rh::proj::directx::perspective(
            vfov,
            aspect,
            camera::NEAR,
            camera::FAR,
        ) * view_matrix,
    }
}

/// The scene file's own specular style, never a mod manifest: capture loads
/// none. Absent keeps the renderer's default, pixel. Applied before the
/// level installs, though the style is per-frame state that no install reads.
pub(super) fn apply_scene_specular(renderer: &mut Renderer, scene: &CaptureScene) {
    if let Some(style) = scene.specular_style {
        renderer.set_specular_style(style.renderer());
    }
    log::info!("[Capture] Specular style: {:?}", renderer.specular_style());
}

/// The scene file's own Surface Depth range, never a player's setting. Absent
/// keeps the offscreen renderer's 1.0, the materials' authored distances, so a
/// scene that names no range renders the frame it did before the key existed.
/// Applied before the textures install, so every material packs at it.
pub(super) fn apply_scene_surface_depth(renderer: &mut Renderer, scene: &CaptureScene) {
    if let Some(range) = scene.surface_depth_range {
        renderer.set_surface_depth(SurfaceDepthTier {
            quality: SurfaceDepthQuality::On,
            range,
        });
    }
    log::info!(
        "[Capture] Surface Depth range: {}",
        renderer.surface_depth().range
    );
}

/// The scene file's own reflection settings, never player options or a mod
/// manifest: the style, then the tier, then the march overrides over the
/// tier's preset (steps, divisor, thickness, then the target fraction).
/// Applied before the fluid install, so the install sizes the target once.
/// Absent fields keep the renderer's defaults: pixel, high, high's preset.
/// At a tier that runs no screen-space layer (off, low) the march overrides
/// have nothing to override and are ignored with a warning.
pub(super) fn apply_scene_reflection(renderer: &mut Renderer, scene: &CaptureScene) {
    if let Some(style) = scene.reflection_style {
        renderer.set_fluid_reflection_style(style.renderer());
    }
    if let Some(quality) = scene.reflection_quality {
        renderer.set_reflection_quality(quality.renderer());
    }
    let quality = renderer.reflection_quality();
    if let Some(march) = scene.reflection_march {
        if quality.runs_screen_space() {
            if let Some(steps) = march.steps {
                renderer.set_reflection_march_step_budget(steps);
            }
            if let Some(divisor) = march.divisor {
                renderer.set_reflection_march_rows_per_stride_pixel(divisor);
            }
            if let Some(thickness) = march.thickness {
                renderer.set_reflection_march_thickness(thickness);
            }
            if let Some(fraction) = march.fraction {
                let applied = renderer.set_reflection_target_fraction(fraction);
                debug_assert!(applied, "a validated fraction applies at {quality:?}");
            }
        } else {
            log::warn!(
                "[Capture] reflection_march ignored: reflection tier {quality:?} runs no \
                 screen-space layer"
            );
        }
    }
    log::info!(
        "[Capture] Fluid reflections: {quality:?}, {:?} style, target fraction {:?}, \
         {} steps, divisor {}, thickness {} m",
        renderer.fluid_reflection_style(),
        renderer.reflection_target_fraction(),
        renderer.reflection_march_step_budget(),
        renderer.reflection_march_rows_per_stride_pixel(),
        renderer.reflection_march_thickness(),
    );
}
