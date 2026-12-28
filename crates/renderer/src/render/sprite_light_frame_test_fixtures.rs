//! Fixtures for the sprite light GPU proofs: an empty level whose bake and light
//! list say what each proof needs of them, and a sheet with or without a normal
//! map.
//! See: context/lib/rendering_pipeline.md §7.4

use glam::Vec3;
use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
use postretro_level_format::billboard_direct_scatter_volume::{
    BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16, BillboardDirectScatterVolumeSection,
};
use postretro_level_format::chunk_light_list::{
    ChunkEntry, ChunkLightListSection, DEFAULT_PER_CHUNK_CAP,
};
use postretro_level_format::lightmap::f32_to_f16_bits;
use postretro_level_format::prm::{
    PrmFile, PrmFormat, PrmHeader, PrmSlot, PrmSlots, STAGE_VERSION, bc5_level_count,
    cache_filename_for_key, expected_level_count,
};
use postretro_level_format::sh_volume::AnimationDescriptor;
use postretro_level_format::sprite_collection::find_sprite_collection;
use postretro_level_loader::MapLight;
use postretro_render_cpu::loaded_texture::level_byte_size;

use super::cutout_frame_test_fixtures::scene_texels;
use super::cutout_sprite_frame_test::CHIP;
use super::fluid_baked_frame_test_fixtures::{sh_section, with_worldless_level};
use super::fluid_reflection_frame_test_fixtures::view_from;
use super::{LevelGeometry, Renderer, SpriteCollectionRegistration};

/// The baked direct light a lit probe holds, per channel, and what one animated
/// light adds at full brightness.
pub(super) const DIRECT: f32 = 0.125;

/// What the bake holds for sprites. Its probes stand at x = -1 and x = 1.
#[derive(Clone, Copy)]
pub(super) struct BakedLight<'a> {
    /// Static light at the first probes and at the second.
    probes: [f32; 2],
    /// Each animated light's live brightness, by descriptor slot.
    animated: &'a [f32],
}

impl<'a> BakedLight<'a> {
    pub const NONE: Self = Self {
        probes: [0.0; 2],
        animated: &[],
    };
    /// The same everywhere.
    pub const EVEN: Self = Self {
        probes: [DIRECT; 2],
        ..Self::NONE
    };
    /// As a wall between the probes leaves it: light at x = -1 alone.
    pub const WALLED: Self = Self {
        probes: [DIRECT, 0.0],
        ..Self::NONE
    };

    /// Animated light alone, each light's share the same everywhere.
    pub const fn animated(live: &'a [f32]) -> Self {
        Self {
            animated: live,
            ..Self::NONE
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sheet {
    Plain,
    /// With a normal map whose columns lean out from the middle.
    Domed,
}

/// Install an empty level under `lights`, its one chunk naming each static one,
/// and `sheet` as the chip's art.
pub(super) fn install(
    renderer: &mut Renderer,
    lights: &[MapLight],
    baked: BakedLight<'_>,
    sheet: Sheet,
) {
    const PROBES: [u32; 3] = [2, 2, 2];
    let (origin, cell) = ([-1.0, -4.0, -4.0], [2.0, 8.0, 8.0]);
    let mut sh = sh_section(origin, cell, PROBES, |_| Vec3::ZERO);
    sh.animation_descriptors = baked
        .animated
        .iter()
        .map(|&brightness| AnimationDescriptor {
            period: 1.0,
            base_color: [1.0; 3],
            brightness: vec![brightness],
            ..Default::default()
        })
        .collect();
    let scatter = BillboardDirectScatterVolumeSection {
        grid_origin: origin,
        cell_size: cell,
        grid_dimensions: PROBES,
        scatter_rgba: (0..PROBES.iter().product::<u32>())
            .flat_map(|probe| {
                let light = f32_to_f16_bits(baked.probes[(probe % PROBES[0]) as usize]);
                [
                    light,
                    light,
                    light,
                    BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16,
                ]
            })
            .collect(),
    };
    let slots: Vec<u32> = (0..baked.animated.len() as u32).collect();
    let one = f32_to_f16_bits(DIRECT);
    let deltas = AnimatedBillboardDirectScatterDeltaVolumesSection {
        animation_descriptor_indices: slots.clone(),
        affinity_factor: 4,
        affinity_dims: [1, 1, 1],
        affinity_offsets: vec![0, slots.len() as u32],
        delta_rgba: [one, one, one, 0].repeat(64 * slots.len()),
        affinity_lights: slots,
    };
    let listed = lights.iter().filter(|light| !light.is_dynamic).count() as u32;
    let chunks = ChunkLightListSection {
        grid_origin: [-50.0; 3],
        cell_size: 100.0,
        grid_dimensions: [1, 1, 1],
        has_grid: 1,
        per_chunk_cap: DEFAULT_PER_CHUNK_CAP,
        offsets: vec![ChunkEntry {
            offset: 0,
            count: listed,
        }],
        light_indices: (0..listed).collect(),
    };

    renderer.release_level_resources();
    with_worldless_level(Some(&sh), None, lights, |geometry| {
        renderer
            .install_level_geometry(
                &LevelGeometry {
                    chunk_light_list: Some(&chunks),
                    billboard_direct_scatter_volume: Some(&scatter),
                    animated_billboard_direct_scatter_delta_volumes: (!baked.animated.is_empty())
                        .then_some(&deltas),
                    sh_storage: super::LevelGeometryShStorage::Legacy,
                    ..*geometry
                },
                Default::default(),
            )
            .expect("level resources install");
    });
    register(renderer, sheet);
}

/// Texels across the sheet's one frame: a column of blocks for each lean.
const SIDE: u16 = 16;

/// Give the installed level a white, opaque sheet, as its bake would leave it.
fn register(renderer: &mut Renderer, sheet: Sheet) {
    // An install's uploads leave the queue first, which a frame sees to.
    scene_texels(renderer, view_from(Vec3::NEG_Z, Vec3::ZERO));
    let root = tempfile::tempdir().expect("a sheet folder");
    let folder = root.path().join(CHIP);
    std::fs::create_dir_all(&folder).expect("the sheet's folder");
    image::RgbaImage::from_pixel(SIDE.into(), SIDE.into(), image::Rgba([255; 4]))
        .save(folder.join(format!("{CHIP}_00.png")))
        .expect("the sheet writes");

    let key = find_sprite_collection(&[root.path()], CHIP)
        .expect("the sheet is found")
        .filename_key();
    let normals = (sheet == Sheet::Domed).then(leaning_columns);
    let slot_mask = match normals {
        Some(_) => PrmSlots::DIFFUSE | PrmSlots::NORMAL,
        None => PrmSlots::DIFFUSE,
    };
    let bytes = PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask,
            bundle_hash: key,
            total_body_bytes: 0,
            layer_count: 1,
        },
        slots: [Some(white()), None, normals, None],
    }
    .to_bytes()
    .expect("the sidecar serializes");
    let sidecar = format!("{}.prm", cache_filename_for_key(&key));
    std::fs::write(root.path().join(sidecar), bytes).expect("the sidecar writes");
    renderer.register_smoke_collection(
        CHIP,
        CHIP,
        &[root.path().to_path_buf()],
        root.path(),
        SpriteCollectionRegistration {
            spec_intensity: 1.0,
            spec_exponent: 16.0,
        },
    );
}

fn white() -> PrmSlot {
    let format = PrmFormat::Rgba8UnormSrgb;
    let level_count = expected_level_count(SIDE, SIDE);
    let bytes = (0..level_count)
        .map(|level| {
            let side = u32::from(SIDE >> level).max(1);
            level_byte_size(format, side, side)
        })
        .sum();
    PrmSlot {
        format,
        width: SIDE,
        height: SIDE,
        level_count,
        payload: vec![255; bytes],
    }
}

/// A normal map of upright columns, one block wide, that lean left on its left
/// side and right on its right: 0.6 along x at the outermost.
fn leaning_columns() -> PrmSlot {
    // A block of one value: both endpoints it, every texel the first.
    let channel = |value: u8| [value, value, 0, 0, 0, 0, 0, 0];
    let level_count = bc5_level_count(SIDE, SIDE);
    let mut payload = Vec::new();
    for level in 0..level_count {
        let blocks = u32::from(SIDE >> level) / 4;
        for _row in 0..blocks {
            for column in 0..blocks {
                let across = (column as f32 + 0.5) / blocks as f32 * 2.0 - 1.0;
                let lean = ((across * 0.8 + 1.0) * 127.5).round() as u8;
                payload.extend(channel(lean));
                payload.extend(channel(128));
            }
        }
    }
    PrmSlot {
        format: PrmFormat::Bc5RgUnorm,
        width: SIDE,
        height: SIDE,
        level_count,
        payload,
    }
}
