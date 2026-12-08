// Reflection-probe tile geometry: one tile edge, its interior, its colour mips and the capture's mip-0 texel angle.
// See: context/lib/resource_management.md §5 · build_pipeline.md §Compiler pipeline step 14

use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_TILE_BORDER, REFLECTION_PROBE_TILE_DIMENSION,
    reflection_probe_colour_mip_dimension, reflection_probe_full_colour_mip_count,
    reflection_probe_mip0_texel_angle,
};

/// The edge of the tiles a build captures, border included. Every size the
/// stage derives (interior texels, colour mip edges, the capture's mip-0
/// texel angle) comes from here, so one value sets the whole section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbeTile {
    dimension: u32,
}

impl ProbeTile {
    /// The engine default, the size the section header carried before it
    /// was authored.
    pub(crate) const DEFAULT: Self = Self {
        dimension: REFLECTION_PROBE_TILE_DIMENSION,
    };

    /// The tile edges an author may pick, `--reflection-probe-tile`. The
    /// menu stops at 512 until probes stream: 1024² tiles at the probe cap
    /// would not fit the VRAM floor whole-resident.
    pub(crate) const AUTHORED: [u32; 3] = [128, 256, 512];

    /// The authored tile of edge `dimension`, or `None` off the menu.
    pub(crate) fn authored(dimension: u32) -> Option<Self> {
        Self::AUTHORED
            .contains(&dimension)
            .then_some(Self { dimension })
    }

    /// The authored tile `steps` places along [`Self::AUTHORED`] from this
    /// one, wrapping; a tile off the menu starts from the first.
    pub(crate) fn cycle(self, steps: isize) -> Self {
        let at = Self::AUTHORED
            .iter()
            .position(|&edge| edge == self.dimension)
            .unwrap_or(0) as isize;
        let len = Self::AUTHORED.len() as isize;
        Self {
            dimension: Self::AUTHORED[(at + steps).rem_euclid(len) as usize],
        }
    }

    /// The tile whose interior is `interior` texels square.
    pub(crate) fn of_interior(interior: u32) -> Self {
        Self {
            dimension: interior + 2 * REFLECTION_PROBE_TILE_BORDER,
        }
    }

    /// The tile edge, border included: what the section header carries.
    pub(crate) fn dimension(self) -> u32 {
        self.dimension
    }

    /// Interior texels per edge of mip 0, the texels the capture traces.
    pub(crate) fn interior(self) -> u32 {
        self.mip_interior(0)
    }

    /// α₀: the angle one mip-0 texel spans, which every mip's lobe scales.
    pub(crate) fn mip0_texel_angle(self) -> f32 {
        reflection_probe_mip0_texel_angle(self.dimension)
    }

    /// Colour mips in the full chain, down to one BC6H block.
    pub(crate) fn full_colour_mip_count(self) -> u32 {
        reflection_probe_full_colour_mip_count(self.dimension)
    }

    /// Edge of colour mip `mip`, border included.
    pub(crate) fn mip_dimension(self, mip: u32) -> u32 {
        reflection_probe_colour_mip_dimension(self.dimension, mip)
    }

    /// Interior texels per edge of colour mip `mip`.
    pub(crate) fn mip_interior(self, mip: u32) -> u32 {
        self.mip_dimension(mip) - 2 * REFLECTION_PROBE_TILE_BORDER
    }
}
