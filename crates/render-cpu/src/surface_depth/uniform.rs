//! The per-material uniform: the packed `march` word, the tier the player's
//! level maps to, and the resolve that decides what one material uploads.

use super::cutout::{CutoutClosing, CutoutHoles};
use super::height::{SurfaceRelief, SurfaceReliefLevels};
use postretro_render_data::material::{SurfaceDepth, surface_depth_max_authored};

/// Uniform-word bit offset of the packed base mip level.
pub const SURFACE_DEPTH_BASE_MIP_SHIFT: u32 = 8;
/// Bit width (and therefore ceiling) of the packed base mip level.
pub const SURFACE_DEPTH_BASE_MIP_MASK: u32 = 0xF;
/// Packed flag: the bound specular slot really is a two- or four-channel surface map.
///
/// This bit is the ONLY guard against the R8 placeholder. That placeholder
/// reads `g = 0`, which under the signed encoding is maximum RAISE, not flat —
/// a march that ran on it would lift the whole face by its full depth.
pub const SURFACE_DEPTH_HAS_DEPTH_BIT: u32 = 1 << 12;
/// Uniform-word bit offset of the packed per-fragment self-shadow budget.
///
/// The budget is per-MATERIAL data rather than a shader constant because the
/// player's Surface Depth level is applied by rewriting this buffer, not by
/// compiling a shader variant — this engine has no variant system. Bits 13..16
/// below this field and 20..32 above it are a cutout's
/// (`CUTOUT_COVERAGE_SHIFT`, `CUTOUT_REACH_U_SHIFT`), so the word is full.
pub const SURFACE_DEPTH_SHADOW_BUDGET_SHIFT: u32 = 16;
/// Bit width (and therefore ceiling) of the packed self-shadow budget.
pub const SURFACE_DEPTH_SHADOW_BUDGET_MASK: u32 = 0xF;
/// Ceiling on the packed step count (one byte).
pub const SURFACE_DEPTH_MAX_STEPS: u32 = 0xFF;

/// The mip level the DDA reads the surface map at today.
///
/// This must reach the shader as a *parameter*, never a hardcoded `0` in WGSL.
/// Asset streaming will drop top mips; when it does, this value moves and a
/// hardcoded `0` would silently read non-resident data. The fade-to-flat LOD is
/// driven off the dimensions at this level for the same reason, so a
/// streamed-out surface map flattens gracefully instead of popping.
pub const SURFACE_DEPTH_RESIDENT_BASE_MIP: u32 = 0;

/// Per-fragment cap on dynamic-light self-shadow marches while the feature is
/// `On`. `Off` drops it to zero — see [`SurfaceDepthQuality`].
pub const SURFACE_DEPTH_SHADOW_LIGHT_BUDGET: u32 = 2;

/// The fields the material uniform's trailing `march` word carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SurfaceDepthMarch {
    /// Hard cap on texels the view-ray DDA may walk.
    pub max_steps: u32,
    /// Resident base mip the DDA reads the surface map at.
    pub base_mip: u32,
    /// The bound specular slot really is a two- or four-channel surface map.
    pub has_depth: bool,
    /// Per-fragment cap on dynamic-light self-shadow marches. Zero means the
    /// fragment never runs the second (shadow) DDA at all.
    pub shadow_light_budget: u32,
    /// How far a cutout's holes stay open at a slant; all zero on any other
    /// material.
    pub cutout: CutoutClosing,
}

/// Pack the trailing `march` word of the material uniform.
///
/// Every field is clamped rather than rejected: a nonsense value must degrade
/// to a bounded march, never to an out-of-range `textureLoad` or an unbounded
/// loop.
pub fn pack_surface_depth_march(march: SurfaceDepthMarch) -> u32 {
    let steps = march.max_steps.min(SURFACE_DEPTH_MAX_STEPS);
    let mip = march.base_mip.min(SURFACE_DEPTH_BASE_MIP_MASK);
    let shadow = march
        .shadow_light_budget
        .min(SURFACE_DEPTH_SHADOW_BUDGET_MASK);
    steps
        | (mip << SURFACE_DEPTH_BASE_MIP_SHIFT)
        | (shadow << SURFACE_DEPTH_SHADOW_BUDGET_SHIFT)
        | march.cutout.pack()
        | if march.has_depth {
            SURFACE_DEPTH_HAS_DEPTH_BIT
        } else {
            0
        }
}

/// Unpack the `march` word. The shader performs the identical decode.
pub fn unpack_surface_depth_march(packed: u32) -> SurfaceDepthMarch {
    SurfaceDepthMarch {
        max_steps: packed & SURFACE_DEPTH_MAX_STEPS,
        base_mip: (packed >> SURFACE_DEPTH_BASE_MIP_SHIFT) & SURFACE_DEPTH_BASE_MIP_MASK,
        has_depth: (packed & SURFACE_DEPTH_HAS_DEPTH_BIT) != 0,
        shadow_light_budget: (packed >> SURFACE_DEPTH_SHADOW_BUDGET_SHIFT)
            & SURFACE_DEPTH_SHADOW_BUDGET_MASK,
        cutout: CutoutClosing::unpack(packed),
    }
}

/// Whether the shader marches this material at all: the has-depth bit is set
/// and the authored depth is positive. Mirrors WGSL `surface_depth_has_map`.
///
/// Nothing else may stand in for the bit. A non-surface-map slot reads `g = 0`,
/// which is maximum raise.
pub fn surface_depth_has_map(march_word: u32, depth_meters: f32) -> bool {
    (march_word & SURFACE_DEPTH_HAS_DEPTH_BIT) != 0 && depth_meters > 0.0
}

/// Whether a material carves at all, before how far off it does.
///
/// The player's levels are not a third state here. Each one above Off is `On`
/// with a longer [`SurfaceDepthTier::range`], so it buys reach and never carve
/// quality: a march it skips is a surface that has already faded flat. A tier
/// that kept the march but capped its step budget existed once. It never changed
/// the carve DEPTH; it only made the march resolve short at grazing angles, a
/// cost lever priced in artifacts, so no level changes the depth or the step cap.
///
/// The state is applied by rewriting the per-material uniform BUFFER
/// (`queue.write_buffer`) — never by rebuilding bind groups (which would
/// allocate during gameplay, against `resource_management.md` §8.2) and never
/// by growing the 128-byte group-0 `Uniforms` ABI. That is why every knob it
/// turns lives in this module's packed material row.
///
/// The derivation is here, in the GPU-free crate, rather than in the renderer's
/// GPU call path, so it is unit-testable without an adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceDepthQuality {
    /// Force flat. The material resolves to [`SurfaceDepthUniform::FLAT`], so
    /// the uniform's surface-depth bytes are all zero, the march never runs,
    /// and the render is byte-identical to the pre-Surface-Depth engine.
    Off,
    /// The full effect: the per-prefix values from `Material::surface_depth()`
    /// verbatim, with the full self-shadow budget. The default: Off exists as
    /// an escape hatch, not the effect as an opt-in.
    #[default]
    On,
}

impl SurfaceDepthQuality {
    /// Both states, Off first. The player's three levels (Off, Low and High) are
    /// a separate enum in `postretro`, which maps each to a [`SurfaceDepthTier`] in
    /// `startup/render_profile.rs`; this crate carries no serde.
    pub const ALL: [Self; 2] = [Self::Off, Self::On];

    /// Per-fragment dynamic-light self-shadow budget this state allows.
    pub const fn shadow_light_budget(self) -> u32 {
        match self {
            // The second DDA is the expensive part, and it is the part a
            // struggling GPU pays for per light per fragment.
            Self::Off => 0,
            Self::On => SURFACE_DEPTH_SHADOW_LIGHT_BUDGET,
        }
    }

    /// Apply this state to one material's prefix-driven tuning.
    ///
    /// `Off` returns [`SurfaceDepth::FLAT`] unconditionally, so the packed row
    /// is all zero and the shader's existing has-depth branch skips the march.
    /// `On` is the identity: the per-prefix values reach the GPU unmodified.
    pub fn apply(self, depth: SurfaceDepth) -> SurfaceDepth {
        match self {
            Self::Off => SurfaceDepth::FLAT,
            Self::On => depth,
        }
    }
}

/// What the player's Surface Depth level comes to: whether materials carve, and
/// how far off the carving stays visible.
///
/// The two travel as one value so no path that builds a material can apply one
/// and drop the other. A bare [`SurfaceDepthQuality`] converts to that
/// state at the authored range, `1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceDepthTier {
    pub quality: SurfaceDepthQuality,
    /// Multiplier on every material's `fade_distance_meters`; finite and
    /// positive, which each caller's own option boundary checks. `1.0` uploads
    /// the authored bytes.
    ///
    /// It scales the fade distance alone. The screen-space LOD fade still
    /// flattens a surface once its texels go sub-pixel, so a long range spends
    /// nothing on relief too small to see. The step cap does not follow it: a
    /// far floor is seen at a steeper slant, but the LOD fade shrinks its relief
    /// first, and the rays that starve past the authored range stay as rare as
    /// those inside it.
    pub range: f32,
}

impl Default for SurfaceDepthTier {
    fn default() -> Self {
        SurfaceDepthQuality::default().into()
    }
}

impl From<SurfaceDepthQuality> for SurfaceDepthTier {
    fn from(quality: SurfaceDepthQuality) -> Self {
        Self {
            quality,
            range: 1.0,
        }
    }
}

/// Everything the bind-group builder must decide about one material's march.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceDepthUniform {
    pub depth: SurfaceDepth,
    /// Set from the *loaded* specular slot's format, not from the material
    /// prefix: a prefix that wants depth but whose `.prm` has no `_h` sibling
    /// must skip the march rather than walk the placeholder.
    pub has_depth: bool,
    /// Resident base mip the DDA reads at.
    pub base_mip: u32,
    /// Per-fragment dynamic-light self-shadow budget: full at
    /// `On`, zero at `Off`. Zero means the fragment never runs the shadow DDA.
    pub shadow_light_budget: u32,
    /// The material's relief band, QUANTIZED with its level count. These are
    /// the two floats at uniform bytes 8..16.
    pub relief: SurfaceRelief,
    /// Set by [`Self::with_cutout`]; [`Self::resolve`] leaves it empty.
    pub cutout: CutoutClosing,
}

impl SurfaceDepthUniform {
    /// The flat case: no march, and the shader's has-depth branch is clear.
    pub const FLAT: Self = Self {
        depth: SurfaceDepth::FLAT,
        has_depth: false,
        base_mip: SURFACE_DEPTH_RESIDENT_BASE_MIP,
        shadow_light_budget: 0,
        relief: SurfaceRelief::FLAT,
        cutout: CutoutClosing::NONE,
    };

    /// Resolve a material's prefix-driven tuning against the player's setting
    /// and against what actually loaded.
    ///
    /// `tier`'s state is applied FIRST, so `Off` collapses to [`Self::FLAT`]
    /// before any other decision is made, whatever the range. Its range scales
    /// the fade distance and nothing else.
    /// `specular_is_surface_map` comes from the bound texture's format.
    /// `requested_base_mip` is the residency decision — today always
    /// [`SURFACE_DEPTH_RESIDENT_BASE_MIP`], later whatever streaming has kept
    /// resident — and is clamped against `specular_mip_count` and the packed
    /// field's width so the DDA can never `textureLoad` past the end of the
    /// uploaded chain. `relief` holds the RAW band of every mip measured at
    /// load; the band of that clamped base mip is quantized here with the
    /// material's level count and uploaded, so it bounds exactly what the march
    /// reads. An empty band resolves flat: an all-mid-gray map uploads exactly
    /// what no map does.
    ///
    /// The authored depth is also rejected if non-finite and clamped to
    /// [`surface_depth_max_authored`]. `SurfaceDepth::depth_meters` is a public
    /// field and `is_enabled()` only tests `> 0.0`, which admits `+inf`; an
    /// infinite scale turns every plane-height texel's `solid` into a NaN,
    /// which compares false against both hit rules. The march terminates on
    /// its integer budget regardless, so this is defence in depth rather than
    /// the only guard, but it keeps the ceiling a real constraint on the value
    /// reaching the GPU.
    pub fn resolve(
        depth: SurfaceDepth,
        tier: impl Into<SurfaceDepthTier>,
        specular_is_surface_map: bool,
        specular_mip_count: u32,
        requested_base_mip: u32,
        relief: SurfaceReliefLevels,
    ) -> Self {
        let SurfaceDepthTier { quality, range } = tier.into();
        let mut tuned = quality.apply(depth);
        if !specular_is_surface_map || !tuned.is_enabled() {
            return Self::FLAT;
        }
        // `is_enabled()` rejects NaN, zero and negative but admits `+inf`.
        if !tuned.depth_meters.is_finite() {
            return Self::FLAT;
        }
        let top_level = specular_mip_count
            .saturating_sub(1)
            .min(SURFACE_DEPTH_BASE_MIP_MASK);
        let base_mip = requested_base_mip.min(top_level);
        let band = relief.at(base_mip).quantized(tuned.quantize_levels as f32);
        if band.is_flat() {
            return Self::FLAT;
        }
        // Cap against whichever unit the field is carrying.
        tuned.depth_meters = tuned.depth_meters.min(surface_depth_max_authored());
        tuned.fade_distance_meters *= range;
        Self {
            depth: tuned,
            has_depth: true,
            base_mip,
            shadow_light_budget: quality.shadow_light_budget(),
            relief: band,
            cutout: CutoutClosing::NONE,
        }
    }

    /// This resolve with a cutout's holes on it. A flat resolve keeps none, so
    /// Off never fills. Neither does a coarser base mip: `holes` was measured on
    /// the finest level, and is a count of its texels.
    pub fn with_cutout(self, holes: CutoutHoles) -> Self {
        if !self.has_depth || self.base_mip != SURFACE_DEPTH_RESIDENT_BASE_MIP {
            return self;
        }
        Self {
            cutout: holes.closing(self.depth.quantize_levels as f32),
            ..self
        }
    }

    /// The fields of the trailing word.
    pub fn march(self) -> SurfaceDepthMarch {
        SurfaceDepthMarch {
            max_steps: self.depth.max_steps,
            base_mip: self.base_mip,
            has_depth: self.has_depth,
            shadow_light_budget: self.shadow_light_budget,
            cutout: self.cutout,
        }
    }

    /// The packed trailing word this resolves to.
    pub fn march_word(self) -> u32 {
        pack_surface_depth_march(self.march())
    }
}
