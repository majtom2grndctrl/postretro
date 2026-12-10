// Fluid reflection probe table: the share table's GPU layout and its packing from section 54.
// See: context/lib/rendering_pipeline.md §7.3a · context/lib/resource_management.md §5

use bytemuck::{Pod, Zeroable};
use postretro_level_format::reflection_probes::{
    LEVEL_PROBE_CAP, REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_LOBE_COUNT,
    REFLECTION_PROBE_NO_TILE, REFLECTION_PROBE_WORLD_FIRST_MIP, ReflectionProbeClass,
    ReflectionProbeLightShare, ReflectionProbeRecord, ReflectionProbesSection, WATER_PROBE_CEILING,
};

use super::reflection_probe_gate::usable_probe_section;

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

/// One probe as the shader's `FluidProbe` reads it: three `vec4` (box min,
/// box max, capture point with its array layer in `w`), then its K entries.
/// The layer is the probe's tile in the table's class.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct FluidProbeGpu {
    pub box_min: [f32; 3],
    _pad0: u32,
    pub box_max: [f32; 3],
    _pad1: u32,
    pub capture_point: [f32; 3],
    /// Array layer of the probe's tile in the table's class, or
    /// `REFLECTION_PROBE_NO_TILE` where it holds none (no face of that class
    /// binds it, so no fragment reads it).
    pub layer: u32,
    pub lights: [FluidProbeLightGpu; REFLECTION_PROBE_LIGHTS_PER_PROBE],
}

/// The table's leading `vec4<u32>`: the tile layout every probe of its
/// class shares.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct FluidProbeTableHeader {
    /// The class's tile edge, border included.
    pub tile_dimension: u32,
    pub tile_border: u32,
    pub probe_count: u32,
    /// The authored colour mip the class's mip 0 holds: 0 for water, the
    /// minimum blur for the world-face class, whose blur selection runs
    /// against the authored mip 0 and reads this many mips lower.
    pub first_mip: u32,
}

/// Byte stride of one [`FluidProbeLightGpu`].
pub const FLUID_PROBE_LIGHT_STRIDE: usize = 48;
/// Byte stride of one [`FluidProbeGpu`].
pub const FLUID_PROBE_STRIDE: usize = 240;
/// Byte size of the table's header.
pub const FLUID_PROBE_TABLE_HEADER_BYTES: usize = 16;
/// The whole share table, laid out at the level cap and indexed by level
/// probe id: one uniform binding, written once at install.
pub const FLUID_PROBE_TABLE_BYTES: usize =
    FLUID_PROBE_TABLE_HEADER_BYTES + LEVEL_PROBE_CAP * FLUID_PROBE_STRIDE;

const _: () = assert!(std::mem::size_of::<FluidProbeLightGpu>() == FLUID_PROBE_LIGHT_STRIDE);
const _: () = assert!(std::mem::size_of::<FluidProbeGpu>() == FLUID_PROBE_STRIDE);
const _: () =
    assert!(std::mem::size_of::<FluidProbeTableHeader>() == FLUID_PROBE_TABLE_HEADER_BYTES);
// Uniform-address-space array elements stride by whole vec4.
const _: () = assert!(FLUID_PROBE_STRIDE.is_multiple_of(16));
// The cap fits the portable array-layer floor, and the table at the cap, and
// the water table at the water pool's ceiling, each fit one 64 KiB uniform
// binding (the WebGPU default and D3D's constant-buffer ceiling).
const _: () = assert!(LEVEL_PROBE_CAP <= 256);
const _: () = assert!(FLUID_PROBE_TABLE_BYTES <= 64 * 1024);
const _: () =
    assert!(FLUID_PROBE_TABLE_HEADER_BYTES + WATER_PROBE_CEILING * FLUID_PROBE_STRIDE <= 64 * 1024);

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
    /// `probe`'s row in `class`'s table: its layer is its tile there.
    pub fn pack(probe: &ReflectionProbeRecord, class: ReflectionProbeClass) -> Self {
        Self {
            box_min: probe.box_min,
            _pad0: 0,
            box_max: probe.box_max,
            _pad1: 0,
            capture_point: probe.capture_point,
            layer: probe.tile(class).unwrap_or(REFLECTION_PROBE_NO_TILE),
            lights: probe.lights.map(|share| FluidProbeLightGpu::pack(&share)),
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

/// `class`'s share table bytes, [`FLUID_PROBE_TABLE_BYTES`] long: header,
/// then every probe in record order (indexed by level probe id), zeros past
/// the last. Both classes' tables carry every probe's box, capture point and
/// lights alike; only the header's tile layout and each row's layer differ.
/// No section packs all zeros, which no fragment reads, since every probe
/// index is then [`FLUID_REFLECTION_NO_PROBE`].
pub fn pack_probe_table(
    section: Option<&ReflectionProbesSection>,
    class: ReflectionProbeClass,
) -> Vec<u8> {
    let mut bytes = vec![0u8; FLUID_PROBE_TABLE_BYTES];
    let Some(section) = usable_probe_section(section) else {
        return bytes;
    };
    let header = FluidProbeTableHeader {
        tile_dimension: section.class_tiles(class).tile_dimension,
        tile_border: section.tile_border,
        probe_count: section.probes.len() as u32,
        first_mip: probe_class_first_mip(class),
    };
    bytes[..FLUID_PROBE_TABLE_HEADER_BYTES].copy_from_slice(bytemuck::bytes_of(&header));
    for (index, probe) in section.probes.iter().enumerate() {
        let start = FLUID_PROBE_TABLE_HEADER_BYTES + index * FLUID_PROBE_STRIDE;
        bytes[start..start + FLUID_PROBE_STRIDE]
            .copy_from_slice(bytemuck::bytes_of(&FluidProbeGpu::pack(probe, class)));
    }
    bytes
}
