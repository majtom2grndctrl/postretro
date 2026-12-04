//! Lights before any bake: area-light polygons, buried-light classification,
//! the DataScript stage with its membership manifest, and the light namespaces.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::light_membership::LightMembershipManifest;

use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::buried_lights::BuriedLights;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::reporter::{Reporter, Timings, UnitKind, WallSpan};
use crate::{
    Args, compile_worldspawn_data_script, light_namespaces, map_data, partition,
    resolve_texture_root,
};

/// The Build Summary row for light setup: area lights and buried lights
/// before the DataScript stage, the light namespaces after it.
pub(super) const LIGHT_SETUP_ROW: &str = "Light Setup";

/// Resolve area-light polygons, then classify buried lights; the span they
/// took opens the Light Setup row.
pub(super) fn resolve_area_and_buried_lights(
    args: &Args,
    map_data: &mut map_data::MapData,
    result: &partition::PartitionResult,
    full_exterior_leaves: &HashSet<usize>,
) -> anyhow::Result<(BuriedLights, WallSpan)> {
    let started = Instant::now();
    // Area lights take their polygons from the faces that survived the BSP
    // and that an interior leaf draws, before buried classification, the
    // script's light table and every bake read their origin and reach
    // (research.md O11, O18, O22).
    if !map_data.area_lights.is_empty() {
        let has_emissive_map =
            crate::texture_mips::emissive_map_lookup(&resolve_texture_root(&args.input));
        crate::area_light::resolve_area_lights(
            map_data,
            &result.faces,
            &result.tree,
            full_exterior_leaves,
            has_emissive_map,
        )?;
    }

    // Classify buried lights before the data script runs, so the script's
    // light table already omits lights that will have no runtime entity
    // (`buried_lights.rs`). Classification reads only fields the membership
    // manifest never changes, so it holds for the post-manifest lights the
    // namespaces below are built from.
    let buried_lights = BuriedLights::classify(&result.tree, &map_data.lights);
    buried_lights.warn(&map_data.lights, &map_data.light_source_labels);
    Ok((buried_lights, WallSpan::since(started)))
}

/// What the DataScript stage hands on.
pub(super) struct DataScriptStage {
    pub(super) data_script_section: Option<DataScriptSection>,
    pub(super) membership_manifest: Option<LightMembershipManifest>,
}

/// The DataScript stage; its membership manifest applies to the map's lights.
pub(super) fn run_data_script(
    args: &Args,
    map_data: &mut map_data::MapData,
    buried_lights: &BuriedLights,
    reporter: &Arc<dyn Reporter>,
    timings: &mut Timings,
) -> anyhow::Result<DataScriptStage> {
    let stage_start = begin_stage(reporter.as_ref(), StageId::DataScript);
    let compiled_data_script = compile_worldspawn_data_script(
        &args.input,
        map_data.data_script.as_deref(),
        &map_data.lights,
        buried_lights,
        crate::script_light_membership::map_members_from_map(
            &map_data.kinematic_movers,
            &map_data.trigger_volumes,
            &map_data.map_entities,
        ),
    )?;
    let (data_script_section, membership_manifest) = match compiled_data_script {
        Some(script) => (Some(script.section), Some(script.membership_manifest)),
        None => (None, None),
    };
    if let Some(membership_manifest) = membership_manifest.as_ref() {
        let inventory = crate::script_light_membership::apply_manifest(
            &mut map_data.lights,
            &map_data.light_start_active_defaults,
            membership_manifest,
        )?;
        crate::script_light_membership::log_inventory(&inventory, &map_data.lights, buried_lights);
    }
    // Every cached bake stage keys from the post-injection light namespaces or
    // their `MapLight` records, so a manifest membership change produces a
    // different cache key without a cache-epoch bump. The compiled script bytes
    // are packed uncached into DataScript and do not affect bake output unless
    // their evaluated manifest changes membership.
    stage_units::whole_stage(reporter.as_ref(), StageId::DataScript, UnitKind::Fresh);
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::DataScript,
        stage_start,
        data_script_section.is_some(),
    );
    Ok(DataScriptStage {
        data_script_section,
        membership_manifest,
    })
}

/// The post-manifest light namespaces and the slots read through them.
pub(super) struct LightNamespaces<'l> {
    pub(super) static_baked_lights: light_namespaces::StaticBakedLights<'l>,
    pub(super) animated_baked_lights: light_namespaces::AnimatedBakedLights<'l>,
    pub(super) alpha_lights_ns: light_namespaces::AlphaLightsNs<'l>,
    pub(super) raw_slot_for_map_light: Vec<u32>,
    pub(super) script_mutable_descriptor_slots: ScriptMutableDescriptorSlots,
}

/// Form the light namespaces from the post-manifest lights, closing the
/// Light Setup row its first `setup_span` opened.
pub(super) fn form_light_namespaces<'l>(
    map_data: &'l map_data::MapData,
    buried_lights: &BuriedLights,
    membership_manifest: Option<&LightMembershipManifest>,
    setup_span: WallSpan,
    timings: &mut Timings,
) -> anyhow::Result<LightNamespaces<'l>> {
    let started = Instant::now();
    // Light namespaces form after the manifest applies, from the post-manifest
    // lights, and leave every buried light out.
    let static_baked_lights =
        light_namespaces::StaticBakedLights::from_lights_excluding(&map_data.lights, buried_lights);
    let animated_baked_lights = light_namespaces::AnimatedBakedLights::from_lights_excluding(
        &map_data.lights,
        buried_lights,
    );
    let alpha_lights_ns =
        light_namespaces::AlphaLightsNs::from_lights_excluding(&map_data.lights, buried_lights);
    // A level whose static spec lights overflow the u16 owner index fails here,
    // before any SH, atlas or lightmap work. The fused lightmap stage keeps the
    // same check as a guard for callers that reach it directly.
    crate::shadowmask_bake::check_owner_index_capacity(
        crate::shadowmask_bake::static_spec_light_count(&alpha_lights_ns),
    )?;
    let raw_slot_for_map_light =
        animated_baked_lights.slot_for_source_lights(map_data.lights.len());
    let script_mutable_descriptor_slots = crate::delta_drop_policy::script_mutable_descriptor_slots(
        &map_data.lights,
        membership_manifest,
        &raw_slot_for_map_light,
        animated_baked_lights.len(),
    );

    timings.row_over(LIGHT_SETUP_ROW, vec![setup_span, WallSpan::since(started)]);

    if static_baked_lights.is_empty() {
        log::warn!(
            "[Compiler] No non-animated baked lights: static world geometry will use a white \
             lightmap placeholder. Add at least one static baked light so world lightmaps render \
             correctly. The build will continue."
        );
    }
    Ok(LightNamespaces {
        static_baked_lights,
        animated_baked_lights,
        alpha_lights_ns,
        raw_slot_for_map_light,
        script_mutable_descriptor_slots,
    })
}
