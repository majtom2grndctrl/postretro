// Reflection probe share table: its GPU layout, a slot's row packed from section 54's record, and a pool's empty table.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5

use bytemuck::{Pod, Zeroable};
use postretro_level_format::reflection_probes::{
    REFLECTION_DISTANCE_FADE_START_FRACTION, REFLECTION_PROBE_LIGHTS_PER_PROBE,
    REFLECTION_PROBE_LOBE_COUNT, REFLECTION_PROBE_NO_TILE, REFLECTION_PROBE_WORLD_FIRST_MIP,
    ReflectionProbeClass, ReflectionProbeLightShare, ReflectionProbeRecord,
    ReflectionProbesSection, WATER_PROBE_CEILING,
};

/// u32 words of one share entry's lobe shares, padded to whole `vec4<u32>`.
pub const FLUID_PROBE_SHARE_WORDS: usize = REFLECTION_PROBE_LOBE_COUNT.div_ceil(4) * 4;

/// One share entry as the shader's `FluidProbeLight` reads it: the RGB
/// reference beside the roster index, then one unorm10×3 word per lobe.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct FluidProbeLightGpu {
    pub reference: [f32; 3],
    /// Animated-light roster index; `REFLECTION_PROBE_NO_LIGHT` is unused.
    pub roster_index: u32,
    /// Per lobe, RGB share as unorm10×3 ([`pack_unorm10x3`]); the tail pads.
    pub shares: [u32; FLUID_PROBE_SHARE_WORDS],
}

/// One slot's row as the shader's `FluidProbe` reads it: three `vec4` (box
/// min, box max, capture point with its slot in `w`), then its K entries.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct FluidProbeGpu {
    pub box_min: [f32; 3],
    _pad0: u32,
    pub box_max: [f32; 3],
    _pad1: u32,
    pub capture_point: [f32; 3],
    /// Where the row's probe sits in its pool's arrays: its slot. For water
    /// the array layer; for the world pool layer `layer / 4` at 2×2 place
    /// `layer % 4` (`reflection_probe_pool::world_slot_layer`). A free row
    /// holds `REFLECTION_PROBE_NO_TILE`, which the sums pass skips; no map
    /// entry names a free slot, so no fragment reads it.
    pub layer: u32,
    pub lights: [FluidProbeLightGpu; REFLECTION_PROBE_LIGHTS_PER_PROBE],
}

/// The table's two leading `vec4`s: `tile`, the tile layout every probe of
/// its class shares, then `reach`, the reflection distance its faces' stack
/// fades out across.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct FluidProbeTableHeader {
    /// The class's tile edge, border included.
    pub tile_dimension: u32,
    pub tile_border: u32,
    /// The pool's slots, the rows the sums pass may evaluate.
    pub slot_count: u32,
    /// The authored colour mip the class's mip 0 holds: 0 for water, the
    /// minimum blur for the world-face class, whose blur selection runs
    /// against the authored mip 0 and reads this many mips lower.
    pub first_mip: u32,
    /// The world-face class: the section header's reflection distance,
    /// metres, where a glossy face's probe and floor screen-space weight
    /// reaches 0. Water has none and holds 0, which no water reader reads.
    pub reflection_distance: f32,
    /// The world-face class: where that fade begins, the distance times
    /// `REFLECTION_DISTANCE_FADE_START_FRACTION`; 0 for water.
    pub reflection_fade_start: f32,
    pub _pad: [u32; 2],
}

/// Byte stride of one [`FluidProbeLightGpu`].
pub const FLUID_PROBE_LIGHT_STRIDE: usize = 48;
/// Byte stride of one [`FluidProbeGpu`].
pub const FLUID_PROBE_STRIDE: usize = 240;
/// Byte size of the table's header.
pub const FLUID_PROBE_TABLE_HEADER_BYTES: usize = 32;
/// The water pool's share table, laid out at the water ceiling and indexed
/// by water slot: one uniform binding, a row written per install.
pub const FLUID_PROBE_TABLE_BYTES: usize =
    FLUID_PROBE_TABLE_HEADER_BYTES + WATER_PROBE_CEILING * FLUID_PROBE_STRIDE;

const _: () = assert!(std::mem::size_of::<FluidProbeLightGpu>() == FLUID_PROBE_LIGHT_STRIDE);
const _: () = assert!(std::mem::size_of::<FluidProbeGpu>() == FLUID_PROBE_STRIDE);
const _: () =
    assert!(std::mem::size_of::<FluidProbeTableHeader>() == FLUID_PROBE_TABLE_HEADER_BYTES);
// Uniform-address-space array elements stride by whole vec4.
const _: () = assert!(FLUID_PROBE_STRIDE.is_multiple_of(16));
// The water ceiling fits the portable array-layer floor (one tile per layer),
// and the water table at the ceiling fits one 64 KiB uniform binding (the
// WebGPU default and D3D's constant-buffer ceiling).
const _: () = assert!(WATER_PROBE_CEILING <= 256);
const _: () = assert!(FLUID_PROBE_TABLE_BYTES <= 64 * 1024);

/// RGB in [0, 1] as three 10-bit unorm fields, red lowest. Non-finite
/// channels pack as 0, so a NaN share never reaches the shader.
pub fn pack_unorm10x3(rgb: [f32; 3]) -> u32 {
    let quantize = |channel: f32| -> u32 {
        if channel.is_finite() {
            (channel.clamp(0.0, 1.0) * 1023.0 + 0.5) as u32
        } else {
            0
        }
    };
    quantize(rgb[0]) | (quantize(rgb[1]) << 10) | (quantize(rgb[2]) << 20)
}

impl FluidProbeLightGpu {
    pub fn pack(share: &ReflectionProbeLightShare) -> Self {
        let mut shares = [0; FLUID_PROBE_SHARE_WORDS];
        for (word, lobe) in shares.iter_mut().zip(&share.shares) {
            *word = pack_unorm10x3(*lobe);
        }
        Self {
            reference: share.reference,
            roster_index: share.roster_index,
            shares,
        }
    }
}

impl FluidProbeGpu {
    /// `probe`'s row at `slot`: its record's box, capture point and lights,
    /// the same in either class's table.
    pub fn pack(probe: &ReflectionProbeRecord, slot: u32) -> Self {
        Self {
            box_min: probe.box_min,
            _pad0: 0,
            box_max: probe.box_max,
            _pad1: 0,
            capture_point: probe.capture_point,
            layer: slot,
            lights: probe.lights.map(|share| FluidProbeLightGpu::pack(&share)),
        }
    }

    /// A free slot's row: zeros, with no light and no slot.
    pub fn free() -> Self {
        Self {
            layer: REFLECTION_PROBE_NO_TILE,
            ..Self::zeroed()
        }
    }
}

/// The authored colour mip `class`'s mip 0 holds.
pub fn probe_class_first_mip(class: ReflectionProbeClass) -> u32 {
    match class {
        ReflectionProbeClass::Water => 0,
        ReflectionProbeClass::World => REFLECTION_PROBE_WORLD_FIRST_MIP,
    }
}

/// `class`'s table header over a pool of `slot_count` slots of `section`'s
/// tiles. The world-face class carries the section header's reflection
/// distance and its fade start, so a level draws at the distance it was
/// fitted at; water never gains one.
pub fn probe_table_header(
    section: &ReflectionProbesSection,
    class: ReflectionProbeClass,
    slot_count: usize,
) -> FluidProbeTableHeader {
    let (reflection_distance, reflection_fade_start) = match class {
        ReflectionProbeClass::Water => (0.0, 0.0),
        ReflectionProbeClass::World => (
            section.reflection_distance,
            section.reflection_distance * REFLECTION_DISTANCE_FADE_START_FRACTION,
        ),
    };
    FluidProbeTableHeader {
        tile_dimension: section.class_tiles(class).tile_dimension,
        tile_border: section.tile_border,
        slot_count: slot_count as u32,
        first_mip: probe_class_first_mip(class),
        reflection_distance,
        reflection_fade_start,
        _pad: [0; 2],
    }
}

/// Bytes of a table of `rows` rows: header, then the rows.
pub fn probe_table_bytes(rows: usize) -> usize {
    FLUID_PROBE_TABLE_HEADER_BYTES + rows * FLUID_PROBE_STRIDE
}

/// The world pool's table over `slots` slots, one row at least so a pool of
/// none still binds.
pub fn world_probe_table_bytes(slots: usize) -> usize {
    probe_table_bytes(slots.max(1))
}

/// A table of `rows` rows under `header`, every row free: what a pool's table
/// holds before its first install. Install writes a slot's row; eviction
/// writes it free again.
pub fn empty_probe_table(header: FluidProbeTableHeader, rows: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(probe_table_bytes(rows));
    bytes.extend_from_slice(bytemuck::bytes_of(&header));
    for _ in 0..rows {
        bytes.extend_from_slice(bytemuck::bytes_of(&FluidProbeGpu::free()));
    }
    bytes
}
