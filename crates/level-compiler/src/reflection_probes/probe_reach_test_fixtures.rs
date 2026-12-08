// Capture-reach fixtures: sealed corridors whose far ends lie past a probe's reach, the edits placed on and off its segments, and runs at a reach.
// See: context/lib/testing_guide.md §4

use std::collections::HashMap;

use glam::Vec3;
use postretro_level_format::alpha_lights::{AlphaLightsSection, AlphaShadowType};
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_RGBA16F, LightmapMode, LightmapSection};
use postretro_level_format::reflection_probes::ReflectionProbesSection;

use super::probe_cache_test_fixtures::run;
use super::probe_reach::{CaptureReach, ProbeReach, TexelNotes};
use super::reflection_probes_test_fixtures::{
    GeometryBuilder, fluid_volume, rect, up_rect, volumes,
};
use super::tests::{
    Extras, LitFloorRoom, alpha_light, uniform_block, with_inputs, write_solid_prm,
};
use super::{ReflectionProbeInputs, ReflectionProbeOutcome};
use crate::cache::StageCache;
use crate::map_data::MapReflectionVolume;

/// Where a corridor's end wall stands, along +x from its room's centre.
pub(super) const CORRIDOR_END: f32 = 40.0;
/// Where each corridor's floor, ceiling and side walls split along x: short
/// pieces near the room, so a face hit within reach spans no far part, and
/// one long piece past them.
const SPLITS: [f32; 6] = [-3.0, 1.0, 5.0, 9.0, 13.0, CORRIDOR_END];
/// Corridor `c` runs at z = `CORRIDOR_PITCH`·c; none sees another.
pub(super) const CORRIDOR_PITCH: f32 = 20.0;
/// Faces per corridor: four per piece, then the west and end walls.
pub(super) const CORRIDOR_FACES: usize = 4 * (SPLITS.len() - 1) + 2;

/// `count` sealed corridors, each a 6 × 3 m section from x −3 to
/// [`CORRIDOR_END`], with a 2 m pool at 0.5 m round x = 0 and an authored
/// box over its first 6 m, x −3..3: so its box corner is about 4.9 m and
/// the default reach about 9.9 m, while its rays reach 40 m down the
/// corridor. Each face its own lightmap block, lit at 1. Corridor `c`'s
/// first face is `CORRIDOR_FACES`·c, its near floor piece first. `more`
/// adds faces after every corridor's.
pub(super) fn corridors(count: u32, more: impl FnOnce(&mut GeometryBuilder)) -> LitFloorRoom {
    corridors_ending(count, CORRIDOR_END, more)
}

/// [`corridors`] with every end wall at `end`.
pub(super) fn corridors_ending(
    count: u32,
    end: f32,
    more: impl FnOnce(&mut GeometryBuilder),
) -> LitFloorRoom {
    let mut builder = GeometryBuilder::default();
    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let mut block = 0u16;
    let mut push = |builder: &mut GeometryBuilder, normal, corners: [Vec3; 4], texture| {
        block += 1;
        builder.push_face(
            normal,
            &corners,
            texture,
            Vec3::new(-3.0, 0.0, -3.0),
            block,
            uvs,
        );
    };
    let mut splits = SPLITS;
    *splits.last_mut().expect("splits") = end;
    for c in 0..count {
        let z = CORRIDOR_PITCH * c as f32;
        for piece in splits.windows(2) {
            let (lo, hi) = (
                Vec3::new(piece[0], 0.0, z - 3.0),
                Vec3::new(piece[1], 3.0, z + 3.0),
            );
            push(&mut builder, Vec3::Y, rect(lo, hi, 1, lo.y), 0);
            push(&mut builder, Vec3::NEG_Y, rect(lo, hi, 1, hi.y), 1);
            push(&mut builder, Vec3::Z, rect(lo, hi, 2, lo.z), 1);
            push(&mut builder, Vec3::NEG_Z, rect(lo, hi, 2, hi.z), 1);
        }
        let (lo, hi) = (Vec3::new(-3.0, 0.0, z - 3.0), Vec3::new(end, 3.0, z + 3.0));
        push(&mut builder, Vec3::X, rect(lo, hi, 0, lo.x), 1);
        push(&mut builder, Vec3::NEG_X, rect(lo, hi, 0, hi.x), 1);
    }
    more(&mut builder);
    let geometry = builder.finish(vec!["floor".to_string(), "wall".to_string()]);
    let prm_dir = tempfile::tempdir().unwrap();
    write_solid_prm(prm_dir.path(), [1; 32], [200, 80, 40, 255]);
    write_solid_prm(prm_dir.path(), [2; 32], [90, 140, 200, 255]);
    let blocks = (0..geometry.face_index_ranges.len())
        .map(|_| uniform_block(8, 8, 1.0))
        .collect();
    LitFloorRoom {
        geometry,
        lightmap: LightmapSection {
            direction_texel_scale: 1,
            irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
            mode: LightmapMode::Shadowed,
            blocks,
        },
        keys: HashMap::from([
            ("floor".to_string(), [1; 32]),
            ("wall".to_string(), [2; 32]),
        ]),
        prm_dir,
        extras: Extras {
            authored: (0..count).map(corridor_box).collect(),
            ..Extras::default()
        },
    }
}

/// Corridor `c`'s authored box: its first 6 m, above the pool.
pub(super) fn corridor_box(c: u32) -> MapReflectionVolume {
    let z = CORRIDOR_PITCH * c as f32;
    MapReflectionVolume {
        source_entity: 30 + c,
        source_label: format!("entity {} 'reflection_volume'", 30 + c),
        min: [-3.0, 0.4, z - 3.0],
        max: [3.0, 3.0, z + 3.0],
        capture_offset: None,
    }
}

/// Every corridor's pool, in corridor order.
pub(super) fn corridor_pools(count: u32) -> EnvironmentVolumesSection {
    volumes(
        (0..count)
            .map(|c| {
                let z = CORRIDOR_PITCH * c as f32;
                fluid_volume(20 + c, &[up_rect(-1.0, z - 1.0, 1.0, z + 1.0, 0.5)])
            })
            .collect(),
    )
}

/// A 1 × 1 m panel facing the room across corridor `c` at `x`, 1–2 m up:
/// an edit at that distance down it.
pub(super) fn panel_at(builder: &mut GeometryBuilder, c: u32, x: f32) {
    let z = CORRIDOR_PITCH * c as f32;
    let corners = rect(Vec3::new(x, 1.0, z - 0.5), Vec3::new(x, 2.0, z + 0.5), 0, x);
    builder.push_face(Vec3::NEG_X, &corners, 1, Vec3::ZERO, 0, [[0.0; 2]; 4]);
}

/// A 1 m wide, 0.4 m high step 1.5 m down corridor `c`, under its capture
/// point's horizon: the probe's rays toward it re-trace.
pub(super) fn step_near(builder: &mut GeometryBuilder, c: u32) {
    let z = CORRIDOR_PITCH * c as f32;
    let corners = rect(
        Vec3::new(1.5, 0.0, z - 0.5),
        Vec3::new(1.5, 0.4, z + 0.5),
        0,
        1.5,
    );
    builder.push_face(Vec3::NEG_X, &corners, 1, Vec3::ZERO, 0, [[0.0; 2]; 4]);
}

/// One sdf light 30 m down corridor 0, with no chunk grid, so every hit's
/// selection may pick it: its shadow segments from the corridor's near
/// faces run far past the reach.
pub(super) fn far_light(room: &mut LitFloorRoom) {
    room.extras.alpha_lights = AlphaLightsSection {
        lights: vec![alpha_light(
            [30.0, 2.5, 0.0],
            [1.0, 0.8, 0.6],
            60.0,
            AlphaShadowType::Sdf,
        )],
    };
}

/// Corridor `c`'s near floor piece's lightmap block at `irradiance`: a light
/// edit its probe reads.
pub(super) fn relight_near_floor(room: &mut LitFloorRoom, c: u32, irradiance: f32) {
    room.lightmap.blocks[CORRIDOR_FACES * c as usize] = uniform_block(8, 8, irradiance);
}

/// One stage run of `room` over `environment` at `reach`, over `cache`.
pub(super) fn run_at(
    room: &LitFloorRoom,
    environment: &EnvironmentVolumesSection,
    reach: CaptureReach,
    cache: Option<&StageCache>,
) -> ReflectionProbeOutcome {
    with_inputs(room, environment, |inputs| {
        run(&ReflectionProbeInputs { reach, ..*inputs }, cache)
    })
}

/// [`run_at`] keeping every texel's notes.
pub(super) fn notes_at(
    room: &LitFloorRoom,
    environment: &EnvironmentVolumesSection,
    reach: CaptureReach,
) -> (ReflectionProbeOutcome, TexelNotes) {
    with_inputs(room, environment, |inputs| {
        let outcome = run(
            &ReflectionProbeInputs {
                reach,
                texel_notes: true,
                ..*inputs
            },
            None,
        );
        let notes = outcome.texel_notes.clone();
        (outcome, notes)
    })
}

/// The section's bytes, cold at `reach`.
pub(super) fn cold_at(
    room: &LitFloorRoom,
    environment: &EnvironmentVolumesSection,
    reach: CaptureReach,
) -> Vec<u8> {
    bytes_of(&run_at(room, environment, reach, None))
}

pub(super) fn bytes_of(outcome: &ReflectionProbeOutcome) -> Vec<u8> {
    section(outcome).to_bytes()
}

pub(super) fn section(outcome: &ReflectionProbeOutcome) -> &ReflectionProbesSection {
    outcome.section.as_ref().expect("a probe is kept")
}

/// Probe `layer`'s colour chain, distance tile and light shares in
/// `section`: what one probe contributes to it.
pub(super) fn probe_part(
    section: &ReflectionProbesSection,
    layer: usize,
) -> (Vec<u8>, Vec<u8>, String) {
    let colour = section.tiles.len() / section.probes.len();
    let distance = section.distances.len() / section.probes.len();
    (
        section.tiles[layer * colour..(layer + 1) * colour].to_vec(),
        section.distances[layer * distance..(layer + 1) * distance].to_vec(),
        format!("{:?}", section.probes[layer].lights),
    )
}

/// The effective reach of each probe in `notes`, in metres.
pub(super) fn reaches(notes: &TexelNotes) -> Vec<f32> {
    notes.reach.iter().map(|reach| reach.metres()).collect()
}

/// Whether every probe in `notes` keyed at full reach.
pub(super) fn all_full(notes: &TexelNotes) -> bool {
    notes.reach.iter().all(|reach| *reach == ProbeReach::Full)
}
