// Probe cache fixtures: the entry and summary files a build leaves, and the per-probe stage key read from them.
// See: context/lib/testing_guide.md §4

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use glam::Vec3;
use postretro_level_format::alpha_lights::{AlphaLightsSection, AlphaShadowType};
use postretro_level_format::area_glow::{AreaGlowLight, AreaGlowSection};
use postretro_level_format::chunk_light_list::{ChunkEntry, ChunkLightListSection};
use postretro_level_format::delta_sh_volumes::{AFFINITY_FACTOR, DeltaShVolumesSection};
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::{
    IRRADIANCE_FORMAT_RGBA16F, LightmapMode, LightmapSection, f32_to_f16_bits,
};
use postretro_level_format::prm::{
    PrmFile, PrmFormat, PrmHeader, PrmSlot, PrmSlots, STAGE_VERSION as PRM_STAGE_VERSION,
    cache_filename_for_key, expected_level_count,
};
use postretro_level_format::probe_depth_tiles::{PROBE_DEPTH_TILE_TEXELS, ProbeDepthTilesSection};
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_level_format::sh_reconstruct::Level;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::exclusion::ExclusionConstants;
use super::reflection_probes_test_fixtures::{
    GeometryBuilder, dense_sh_volume, fluid_volume, rect, up_rect, volumes,
};
use super::tests::{
    Extras, LitFloorRoom, alpha_light, descriptor, uniform_block, uniform_weight_maps, with_inputs,
    write_solid_prm,
};
use super::{
    ReflectionProbeInputs, ReflectionProbeOutcome, bake_or_load_reflection_probes,
    bake_or_load_under,
};
use crate::bake_control::BakeControl;
use crate::cache::{ProbePart, StageCache};
use crate::governor::Governor;
use crate::reporter::StageProgress;

/// The files of one probe part under a cache at `root`, sorted.
pub(super) fn part_files(root: &Path, part: ProbePart) -> Vec<String> {
    let dir = root.join("reflection-probes").join(part.dir());
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The per-probe stage key of `inputs` under the rule's `constants`: the
/// entry keys a cold build files, one per probe, sorted.
pub(super) fn entry_keys_under(
    inputs: &ReflectionProbeInputs<'_>,
    constants: &ExclusionConstants,
) -> String {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    bake_or_load_under(
        inputs,
        Some(&cache),
        &BakeControl::unrestricted(),
        constants,
    )
    .expect("the stage bakes");
    part_files(dir.path(), ProbePart::Entry).join(",")
}

/// [`entry_keys_under`] the production rule.
pub(super) fn entry_keys(inputs: &ReflectionProbeInputs<'_>) -> String {
    entry_keys_under(inputs, &ExclusionConstants::PRODUCTION)
}

/// This handle's successful reads and published writes of `part`.
pub(super) fn reads_and_writes(cache: &StageCache, part: ProbePart) -> (u64, u64) {
    let tally = cache.probe_part_tally(part);
    (tally.reads, tally.writes)
}

/// The x spacing of [`rooms`]: room `r` is centred at x = `ROOM_PITCH`·r.
pub(super) const ROOM_PITCH: f32 = 10.0;
/// Faces per room, floor and ceiling first: room `r`'s face `f` is face
/// `6·r + f`.
pub(super) const ROOM_FACES: u32 = 6;

/// `count` closed 6 × 3 × 6 m box rooms in a row along x, 4 m apart, each
/// face its own uniform 8×8 lightmap block lit at 1 (block `face + 1`).
/// Room `r`'s floor shows texture `floor{r}`, its ceiling and walls
/// `wall{r}`, each a solid `.prm` of its own key. No ray from inside one
/// room reaches another.
pub(super) fn rooms(count: u32) -> LitFloorRoom {
    rooms_with(count, |_| {})
}

/// [`rooms`] with `more` faces pushed after every room's six, so no room's
/// face moves.
pub(super) fn rooms_with(count: u32, more: impl FnOnce(&mut GeometryBuilder)) -> LitFloorRoom {
    rooms_open(count, None, more)
}

/// [`rooms_with`], room `open`'s floor turned to face down, so a ray from
/// inside passes its back and misses. Box fit casts no ray below the
/// horizon, so what lies under it fits no box.
pub(super) fn rooms_open(
    count: u32,
    open: Option<u32>,
    more: impl FnOnce(&mut GeometryBuilder),
) -> LitFloorRoom {
    let mut builder = GeometryBuilder::default();
    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let mut names = Vec::new();
    let mut keys = HashMap::new();
    let prm_dir = tempfile::tempdir().unwrap();
    for r in 0..count {
        let centre = ROOM_PITCH * r as f32;
        let (lo, hi) = (
            Vec3::new(centre - 3.0, 0.0, -3.0),
            Vec3::new(centre + 3.0, 3.0, 3.0),
        );
        let (floor, wall) = (2 * r, 2 * r + 1);
        for (name, texture, rgba) in [
            (format!("floor{r}"), floor, [200, 80, 40, 255]),
            (format!("wall{r}"), wall, [90, 140, 200, 255]),
        ] {
            let key = [texture as u8 + 10; 32];
            write_solid_prm(prm_dir.path(), key, rgba);
            keys.insert(name.clone(), key);
            names.push(name);
        }
        let faces = [
            (
                if open == Some(r) {
                    Vec3::NEG_Y
                } else {
                    Vec3::Y
                },
                rect(lo, hi, 1, lo.y),
                floor,
            ),
            (Vec3::NEG_Y, rect(lo, hi, 1, hi.y), wall),
            (Vec3::X, rect(lo, hi, 0, lo.x), wall),
            (Vec3::NEG_X, rect(lo, hi, 0, hi.x), wall),
            (Vec3::Z, rect(lo, hi, 2, lo.z), wall),
            (Vec3::NEG_Z, rect(lo, hi, 2, hi.z), wall),
        ];
        for (f, (normal, corners, texture)) in faces.into_iter().enumerate() {
            let block = (r * ROOM_FACES) as u16 + f as u16 + 1;
            builder.push_face(normal, &corners, texture, lo, block, uvs);
        }
    }
    more(&mut builder);
    LitFloorRoom {
        geometry: builder.finish(names),
        lightmap: LightmapSection {
            direction_texel_scale: 1,
            irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
            mode: LightmapMode::Shadowed,
            blocks: (0..count * ROOM_FACES)
                .map(|_| uniform_block(8, 8, 1.0))
                .collect(),
        },
        keys,
        prm_dir,
        extras: Extras::default(),
    }
}

/// A 2 m pool at 0.5 m in the middle of each listed room, each its own
/// fluid entity and so its own probe, in the order given.
pub(super) fn room_pools(rooms: &[u32]) -> EnvironmentVolumesSection {
    volumes(
        rooms
            .iter()
            .map(|&r| {
                let x = ROOM_PITCH * r as f32;
                fluid_volume(20 + r, &[up_rect(x - 1.0, -1.0, x + 1.0, 1.0, 0.5)])
            })
            .collect(),
    )
}

/// One stage run of `inputs` over `cache` at the default worker count.
pub(super) fn run(
    inputs: &ReflectionProbeInputs<'_>,
    cache: Option<&StageCache>,
) -> ReflectionProbeOutcome {
    bake_or_load_reflection_probes(inputs, cache, &BakeControl::unrestricted())
        .expect("the stage bakes")
}

/// One worker and one permit: probes run a window of one, parts publish in
/// probe order.
pub(super) fn one_worker<R: Send>(f: impl FnOnce(&BakeControl) -> R + Send) -> R {
    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(Arc::new(Governor::new(1, false)), &progress);
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| f(&control))
}

/// The section's bytes, or none.
pub(super) fn bytes(outcome: &ReflectionProbeOutcome) -> Option<Vec<u8>> {
    outcome
        .section
        .as_ref()
        .map(ReflectionProbesSection::to_bytes)
}

/// `room` over `environment` built cold with no cache: the bytes every warm
/// build of the same inputs must equal.
pub(super) fn cold(
    room: &LitFloorRoom,
    environment: &EnvironmentVolumesSection,
) -> Option<Vec<u8>> {
    with_inputs(room, environment, |inputs| bytes(&run(inputs, None)))
}

/// `room` over `environment` built over `cache`, its outcome.
pub(super) fn warm(
    room: &LitFloorRoom,
    environment: &EnvironmentVolumesSection,
    cache: &StageCache,
) -> ReflectionProbeOutcome {
    with_inputs(room, environment, |inputs| run(inputs, Some(cache)))
}

/// A cache in a fresh directory, kept alive beside it.
pub(super) fn fresh_cache() -> (tempfile::TempDir, StageCache) {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    (dir, cache)
}

/// The lattice [`lit_rooms`]' SH covers: 1 m probes from (−4, −1, −4), past
/// every room of three.
pub(super) const ROOMS_SH_DIMS: [u32; 3] = [29, 6, 9];

/// [`ROOMS_SH_DIMS`]' base SH, each probe's tile uniform at `value(x, y, z)`.
pub(super) fn rooms_sh(value: impl Fn(u32, u32, u32) -> [f32; 3]) -> OctahedralShVolumeSection {
    let mut dense = dense_sh_volume(ROOMS_SH_DIMS, value);
    dense.grid_origin = [-4.0, -1.0, -4.0];
    crate::sh_density::pack_indirect_section(dense, Some(Level::L0))
        .unwrap()
        .0
}

/// Id 27 over `base`'s lattice: one entry per affinity cell for `light` of
/// `roster`, every valid probe's tile uniform at `value(bx)`, the cell's x
/// index. Cells 0–1 lie in room 0's reach alone, 5–7 in room 2's alone.
pub(super) fn delta_by_cell(
    base: &OctahedralShVolumeSection,
    roster: u32,
    light: u32,
    value: impl Fn(u32) -> [f32; 3],
) -> DeltaShVolumesSection {
    let factor = u32::from(AFFINITY_FACTOR);
    let grid = base.grid_dimensions;
    let dims = grid.map(|axis| axis.div_ceil(factor));
    let tile = base.tile_dimension as usize;
    let (mut masks, mut offsets, mut lights, mut payload) =
        (Vec::new(), vec![0u32], Vec::new(), Vec::new());
    for bz in 0..dims[2] {
        for by in 0..dims[1] {
            for bx in 0..dims[0] {
                let mut mask = 0u64;
                for local in 0..64u32 {
                    let (lx, ly, lz) = (local % 4, (local / 4) % 4, local / 16);
                    let (x, y, z) = (bx * 4 + lx, by * 4 + ly, bz * 4 + lz);
                    if x < grid[0] && y < grid[1] && z < grid[2] {
                        let probe = (x + y * grid[0] + z * grid[0] * grid[1]) as usize;
                        if base.probes[probe].validity != 0 {
                            mask |= 1 << local;
                        }
                    }
                }
                masks.push(mask);
                if mask != 0 {
                    lights.push(light);
                    for _ in 0..mask.count_ones() as usize * tile * tile {
                        payload.extend(value(bx).map(f32_to_f16_bits));
                    }
                }
                offsets.push(lights.len() as u32);
            }
        }
    }
    DeltaShVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: dims,
        tile_dimension: base.tile_dimension,
        tile_border: base.tile_border,
        animation_descriptor_indices: (0..roster).collect(),
        valid_probe_masks: masks,
        cell_levels: vec![0; (dims[0] * dims[1] * dims[2]) as usize],
        affinity_offsets: offsets,
        affinity_lights: lights,
        delta_subblocks: payload,
    }
}

/// The lattice probe at world (`x`, 0, 0) of [`ROOMS_SH_DIMS`].
pub(super) fn rooms_probe_at(x: f32) -> u32 {
    let [gx, gy, _] = ROOMS_SH_DIMS;
    let (ix, iy, iz) = ((x + 4.0) as u32, 1, 4);
    ix + iy * gx + iz * gx * gy
}

/// Depth tiles for the lattice probes under room 0's and room 2's centres,
/// room 2's at `room_2` moments.
pub(super) fn rooms_depth_tiles(room_0: [f32; 2], room_2: [f32; 2]) -> ProbeDepthTilesSection {
    let tile = |[mean, mean_sq]: [f32; 2]| {
        vec![[f32_to_f16_bits(mean), f32_to_f16_bits(mean_sq)]; PROBE_DEPTH_TILE_TEXELS]
    };
    ProbeDepthTilesSection {
        probe_indices: vec![rooms_probe_at(0.0), rooms_probe_at(2.0 * ROOM_PITCH)],
        texels: [tile(room_0), tile(room_2)].concat(),
    }
}

/// A chunk grid of 10 m cells along x, one per room, each listing its own
/// room's sdf light.
pub(super) fn rooms_chunk_grid(lights: [u32; 3]) -> ChunkLightListSection {
    ChunkLightListSection {
        grid_origin: [-5.0; 3],
        cell_size: ROOM_PITCH,
        grid_dimensions: [3, 1, 1],
        has_grid: 1,
        per_chunk_cap: 4,
        offsets: (0..3)
            .map(|cell| ChunkEntry {
                offset: cell,
                count: 1,
            })
            .collect(),
        light_indices: lights.to_vec(),
    }
}

/// Room `room`'s face `face` (0 floor, 1 ceiling, then the walls).
pub(super) fn room_face(room: u32, face: u32) -> usize {
    (room * ROOM_FACES + face) as usize
}

/// [`rooms`] of three with every input the capture reads, each kept to one
/// room where it can be: base SH over all three, a delta (light 0) in every
/// affinity cell, depth tiles under rooms 0 and 2, light 0's weight map on
/// room 0's ceiling and light 1's on room 2's, a static area glow on room 0's
/// and room 2's west walls, and an sdf light in each room, windowed by a
/// chunk grid of one cell per room.
pub(super) fn lit_rooms() -> LitFloorRoom {
    lit_rooms_with(|_| {})
}

/// [`lit_rooms`] with `more` faces pushed after the rooms'.
pub(super) fn lit_rooms_with(more: impl FnOnce(&mut GeometryBuilder)) -> LitFloorRoom {
    let mut room = rooms_with(3, more);
    room.extras.sh = rooms_sh(|_, _, _| [0.25; 3]);
    room.extras.sh.animation_descriptors = vec![
        descriptor([1.0, 0.5, 0.25], vec![1.0, 0.0, 0.0, 1.0]),
        descriptor([0.25, 0.5, 1.0], Vec::new()),
    ];
    room.extras.delta = Some(delta_by_cell(&room.extras.sh, 2, 0, |_| [0.1, 0.05, 0.025]));
    room.extras.depth_tiles = rooms_depth_tiles([100.0, 10_000.0], [100.0, 10_000.0]);
    uniform_weight_maps(
        &mut room,
        &[
            (room_face(0, 1), &[(0, 0.5)]),
            (room_face(2, 1), &[(1, 0.5)]),
        ],
    );
    room.extras.area_glow = Some(AreaGlowSection {
        lights: [0, 2]
            .map(|r| AreaGlowLight {
                glow: 2.0,
                color: [1.0, 0.75, 0.5],
                intensity: 1.0,
                compose_slot: None,
                faces: vec![room_face(r, 2) as u32],
            })
            .to_vec(),
    });
    room.extras.alpha_lights = AlphaLightsSection {
        lights: (0..3)
            .map(|r| {
                alpha_light(
                    [f64::from(ROOM_PITCH) * f64::from(r), 2.5, 1.0],
                    [1.0, 0.8, 0.6],
                    6.0,
                    AlphaShadowType::Sdf,
                )
            })
            .collect(),
    };
    room.extras.chunk_list = rooms_chunk_grid([0, 1, 2]);
    room
}

/// A `.prm` at `key` whose specular slot passes the glossy opt-in.
pub(super) fn write_glossy_prm(dir: &Path, key: [u8; 32]) {
    let texel: [u8; 4] = [200, 127, 200, 255];
    let prm = PrmFile {
        header: PrmHeader {
            stage_version: PRM_STAGE_VERSION,
            slot_mask: PrmSlots::DIFFUSE | PrmSlots::SPECULAR,
            bundle_hash: [0; 32],
            total_body_bytes: 0,
            layer_count: 1,
        },
        slots: [
            Some(PrmSlot {
                format: PrmFormat::Rgba8UnormSrgb,
                width: 4,
                height: 4,
                level_count: 3,
                payload: [16, 4, 1]
                    .iter()
                    .flat_map(|&n| [160, 160, 160, 255].repeat(n))
                    .collect(),
            }),
            Some(PrmSlot {
                format: PrmFormat::Rgba8Unorm,
                width: 2,
                height: 2,
                level_count: expected_level_count(2, 2),
                payload: [texel.repeat(4), texel.to_vec()].concat(),
            }),
            None,
            None,
        ],
    };
    std::fs::write(
        dir.join(format!("{}.prm", cache_filename_for_key(&key))),
        prm.to_bytes().unwrap(),
    )
    .unwrap();
}
