//! Cutout fill: which far holes the walls of their own relief close, measured
//! from a cutout's texels at load, and how a closed hole shades.
//!
//! A ray that travels further sideways through the relief than its widest hole
//! must strike a bar. Past the size where one pixel holds several texels, the
//! march picks one of those texels by chance, so a proven-shut hole is drawn as
//! the average it would settle to instead of being marched.
//!
//! The fill is decided per fragment in `shaders/cutout_fill.wgsl`; the functions
//! here mirror it by name, under the module's usual gap: the texel rate and the
//! view ray's slope arrive as arguments.

use super::height::{SurfaceRelief, surface_height_fraction_from_byte, surface_height_quantize};
use super::shading::SURFACE_DEPTH_AO_STRENGTH;
use super::uniform::SurfaceDepthMarch;
use super::{SURFACE_DEPTH_EPS, above};

/// March-word bit offset of the bars' coverage, in eighths.
pub const CUTOUT_COVERAGE_SHIFT: u32 = 13;
pub const CUTOUT_COVERAGE_MASK: u32 = 0x7;
/// March-word bit offsets of the closing reach on each UV axis, in half texels.
pub const CUTOUT_REACH_U_SHIFT: u32 = 20;
pub const CUTOUT_REACH_V_SHIFT: u32 = 26;
pub const CUTOUT_REACH_MASK: u32 = 0x3F;

/// Screen-space LOD (log2 of texels per pixel) at which a closed hole starts
/// blending from its march to its fill, and the span it takes: 2 to 4 texels.
pub const CUTOUT_FILL_LOD_START: f32 = 1.0;
pub const CUTOUT_FILL_LOD_RANGE: f32 = 1.0;
/// A cutout's own relief fade where nothing is filled. Later than
/// `SURFACE_DEPTH_FADE_LOD_*`: flattening a bar's wall opens the hole behind
/// it, while flattening a solid's relief only moves shading.
pub const CUTOUT_FADE_LOD_START: f32 = 1.0;
pub const CUTOUT_FADE_LOD_RANGE: f32 = 2.0;

/// Highest stored alpha byte of a hole: the cut keeps alpha of a half and up.
const HOLE_MAX_ALPHA: u8 = 127;
const DIFFUSE_BYTES_PER_TEXEL: usize = 4;
const SURFACE_MAP_HEIGHT_OFFSET: usize = 1;

/// What a cutout's alpha and height say about its holes, measured at load and
/// independent of the player's level and the material's quantization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutoutHoles {
    /// Bounding box in texels of the widest hole on each axis; 0 where a hole
    /// runs right round the tile and no travel is far enough.
    pub extent: [u32; 2],
    /// Lowest raw signed height of any bar texel.
    pub bar_floor: f32,
    /// Highest raw signed height of any hole texel.
    pub hole_floor: f32,
    /// Fraction of the tile that is bar.
    pub coverage: f32,
}

impl CutoutHoles {
    /// Nothing to close: not a cutout, no height map, no holes or all holes.
    pub const NONE: Self = Self {
        extent: [0, 0],
        bar_floor: 0.0,
        hole_floor: 0.0,
        coverage: 0.0,
    };

    /// Measure the finest level of a cutout's diffuse (four bytes a texel) and
    /// of its surface map, each `(width, height, bytes)`. Maps of two sizes are
    /// [`Self::NONE`]: their texels do not pair up.
    pub fn measure(
        diffuse: (u32, u32, &[u8]),
        surface_map: (u32, u32, &[u8]),
        surface_bytes_per_texel: usize,
    ) -> Self {
        let (width, height, colour) = diffuse;
        let texels = width as usize * height as usize;
        if (width, height) != (surface_map.0, surface_map.1)
            || texels == 0
            || surface_bytes_per_texel <= SURFACE_MAP_HEIGHT_OFFSET
            || colour.len() < texels * DIFFUSE_BYTES_PER_TEXEL
            || surface_map.2.len() < texels * surface_bytes_per_texel
        {
            return Self::NONE;
        }
        let is_hole = |at: usize| colour[at * DIFFUSE_BYTES_PER_TEXEL + 3] <= HOLE_MAX_ALPHA;
        let mut bars = 0usize;
        // Stored height is inverted: the largest byte is the lowest texel.
        let mut lowest_bar = u8::MIN;
        let mut highest_hole = u8::MAX;
        for at in 0..texels {
            let stored = surface_map.2[at * surface_bytes_per_texel + SURFACE_MAP_HEIGHT_OFFSET];
            if is_hole(at) {
                highest_hole = highest_hole.min(stored);
            } else {
                bars += 1;
                lowest_bar = lowest_bar.max(stored);
            }
        }
        if bars == 0 || bars == texels {
            return Self::NONE;
        }
        Self {
            extent: widest_hole(width as usize, height as usize, is_hole),
            bar_floor: surface_height_fraction_from_byte(lowest_bar),
            hole_floor: surface_height_fraction_from_byte(highest_hole),
            coverage: bars as f32 / texels as f32,
        }
    }

    /// The packed form, at the material's terrace count.
    ///
    /// Once a ray sinks to the lowest bar top it is over a hole, and has the
    /// drop from there to the shallowest hole floor left to travel. If it covers
    /// the widest hole in that drop it strikes a bar. Every rounding here errs
    /// towards leaving the hole open.
    pub fn closing(self, quantize_levels: f32) -> CutoutClosing {
        let drop = surface_height_quantize(self.bar_floor, quantize_levels)
            - surface_height_quantize(self.hole_floor, quantize_levels);
        if !above(drop, 0.0) {
            return CutoutClosing::NONE;
        }
        let reach_half_texels = self.extent.map(|extent| {
            let half_texels = (2.0 * extent as f32 / drop).ceil();
            if half_texels <= CUTOUT_REACH_MASK as f32 {
                half_texels as u32
            } else {
                0
            }
        });
        if reach_half_texels == [0, 0] {
            return CutoutClosing::NONE;
        }
        CutoutClosing {
            reach_half_texels,
            coverage_eighths: ((self.coverage * 8.0).round() as u32).clamp(1, CUTOUT_COVERAGE_MASK),
        }
    }
}

/// The bounding box, per axis, of the widest 8-connected group of holes on the
/// tile, which repeats; 0 on an axis some group wraps round.
///
/// A straight ray that stays over holes stays in one group, so leaving the
/// group's box means crossing a bar whatever the pattern. Corners count as
/// joined because a ray can pass exactly through one.
fn widest_hole(width: usize, height: usize, is_hole: impl Fn(usize) -> bool) -> [u32; 2] {
    // Each visited texel's place in a plane the tile is unrolled onto. Meeting a
    // texel again at another place is what a group that wraps round looks like.
    const UNVISITED: [i32; 2] = [i32::MIN; 2];
    let mut place = vec![UNVISITED; width * height];
    let mut pending = Vec::new();
    let mut widest = [0i32; 2];
    let mut wraps = [false; 2];
    let fold = |at: usize, step: i32, size: usize| match step {
        -1 => (if at == 0 { size } else { at }) - 1,
        1 if at + 1 == size => 0,
        1 => at + 1,
        _ => at,
    };
    for start in 0..width * height {
        if place[start] != UNVISITED || !is_hole(start) {
            continue;
        }
        let origin = [(start % width) as i32, (start / width) as i32];
        place[start] = origin;
        pending.push(start);
        let (mut low, mut high) = (origin, origin);
        while let Some(at) = pending.pop() {
            let here = place[at];
            for axis in 0..2 {
                low[axis] = low[axis].min(here[axis]);
                high[axis] = high[axis].max(here[axis]);
            }
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let next = fold(at / width, dy, height) * width + fold(at % width, dx, width);
                if !is_hole(next) {
                    continue;
                }
                let there = [here[0] + dx, here[1] + dy];
                if place[next] == UNVISITED {
                    place[next] = there;
                    pending.push(next);
                } else {
                    for axis in 0..2 {
                        wraps[axis] |= place[next][axis] != there[axis];
                    }
                }
            }
        }
        for axis in 0..2 {
            widest[axis] = widest[axis].max(high[axis] - low[axis] + 1);
        }
        if wraps == [true; 2] {
            return [0, 0];
        }
    }
    std::array::from_fn(|axis| if wraps[axis] { 0 } else { widest[axis] as u32 })
}

/// A cutout's share of the packed march word. All zero never fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CutoutClosing {
    /// Sideways travel per unit of relief scale that guarantees a hit, along u
    /// and v; 0 = no travel does.
    pub reach_half_texels: [u32; 2],
    /// The bars' share of the tile, 1 to 7 eighths.
    pub coverage_eighths: u32,
}

impl CutoutClosing {
    pub const NONE: Self = Self {
        reach_half_texels: [0, 0],
        coverage_eighths: 0,
    };

    /// Mirrors WGSL `cutout_closing_reach`, in texels.
    pub fn reach(self) -> [f32; 2] {
        self.reach_half_texels.map(|half| half as f32 * 0.5)
    }

    /// Mirrors WGSL `cutout_coverage`.
    pub fn coverage(self) -> f32 {
        self.coverage_eighths as f32 / 8.0
    }

    pub(super) fn pack(self) -> u32 {
        let [u, v] = self
            .reach_half_texels
            .map(|half| half.min(CUTOUT_REACH_MASK));
        (self.coverage_eighths.min(CUTOUT_COVERAGE_MASK) << CUTOUT_COVERAGE_SHIFT)
            | (u << CUTOUT_REACH_U_SHIFT)
            | (v << CUTOUT_REACH_V_SHIFT)
    }

    pub(super) fn unpack(packed: u32) -> Self {
        Self {
            reach_half_texels: [CUTOUT_REACH_U_SHIFT, CUTOUT_REACH_V_SHIFT]
                .map(|shift| (packed >> shift) & CUTOUT_REACH_MASK),
            coverage_eighths: (packed >> CUTOUT_COVERAGE_SHIFT) & CUTOUT_COVERAGE_MASK,
        }
    }
}

/// One fragment's fill. Mirrors WGSL `CutoutFill`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CutoutFill {
    /// 0 marches and cuts as ever; 1 is the settled average.
    pub amount: f32,
    /// Mean depth below the peak at which the blocked rays strike a wall, as a
    /// fraction of the relief scale.
    pub wall_drop: f32,
}

impl CutoutFill {
    pub const OPEN: Self = Self {
        amount: 0.0,
        wall_drop: 0.0,
    };
}

/// The fill of a fragment at `lod` whose view ray moves `travel` texels sideways
/// while it sinks by one relief scale. Mirrors WGSL `cutout_fill`.
pub fn cutout_fill(
    march: SurfaceDepthMarch,
    relief: SurfaceRelief,
    lod: f32,
    travel: [f32; 2],
) -> CutoutFill {
    if !march.has_depth || !above(lod, CUTOUT_FILL_LOD_START) {
        return CutoutFill::OPEN;
    }
    let reach = march.cutout.reach();
    let mut struck = 2.0f32;
    for axis in 0..2 {
        if reach[axis] > 0.0 && travel[axis] >= reach[axis] {
            struck = struck.min(reach[axis] / travel[axis]);
        }
    }
    if struck > 1.0 {
        return CutoutFill::OPEN;
    }
    let band = relief.peak_raise - relief.trough;
    CutoutFill {
        amount: ((lod - CUTOUT_FILL_LOD_START) / CUTOUT_FILL_LOD_RANGE).min(1.0),
        wall_drop: 0.5 * struck * band,
    }
}

/// The relief fade of any cutout at `lod`, whether or not its walls can ever
/// close a hole: full under a fill that is still blending in, since the march is
/// half of the blend; none under a whole one, which reads nothing from it.
/// Mirrors WGSL `cutout_lod_fade`.
pub fn cutout_lod_fade(lod: f32, amount: f32) -> f32 {
    if amount >= 1.0 {
        return 0.0;
    }
    if amount > 0.0 {
        return 1.0;
    }
    (1.0 - (lod - CUTOUT_FADE_LOD_START) / CUTOUT_FADE_LOD_RANGE).clamp(0.0, 1.0)
}

/// Share of the direct light a filled fragment takes: the bars', since a wall
/// strikes dark. Exactly 1 with no fill. Mirrors WGSL `cutout_lit_share`.
pub fn cutout_lit_share(march: SurfaceDepthMarch, fill: CutoutFill) -> f32 {
    1.0 + (march.cutout.coverage() - 1.0) * fill.amount
}

/// Occlusion of the ambient term: the march's own, blending to the average over
/// bar tops and struck walls. `depth_ao` is the light term's debug switch.
/// Exactly `marched` with no fill. Mirrors WGSL `cutout_indirect_ao`.
pub fn cutout_indirect_ao(
    march: SurfaceDepthMarch,
    marched: f32,
    fill: CutoutFill,
    depth_ao: bool,
) -> f32 {
    if !above(fill.amount, 0.0) {
        return marched;
    }
    let walls = if depth_ao {
        1.0 - SURFACE_DEPTH_AO_STRENGTH * fill.wall_drop.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let bars = march.cutout.coverage();
    let settled = bars + (1.0 - bars) * walls;
    marched + (settled - marched) * fill.amount
}

/// Sideways travel in texels over one relief scale, from the view ray's slope in
/// texels per metre of descent and the unfaded scale in metres. The scale is
/// the march's own at full fade.
pub fn cutout_travel(texels_per_descent_metre: [f32; 2], depth_scale_meters: f32) -> [f32; 2] {
    texels_per_descent_metre.map(|slope| slope.abs() * depth_scale_meters.max(SURFACE_DEPTH_EPS))
}

#[cfg(test)]
#[path = "cutout_tests.rs"]
mod tests;
