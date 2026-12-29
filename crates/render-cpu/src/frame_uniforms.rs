// Shared group-0 frame uniform layout, flags, and byte packing.
// See: context/lib/rendering_pipeline.md §4

use glam::{Mat4, Vec3};

pub const UNIFORM_SIZE: usize = 128;
pub const TOTAL_LIGHT_COUNT_OFFSET: u64 = 120;

/// Bit 0 of `Uniforms.sdf_shadow_flags` — an SDF atlas is loaded, so the
/// half-res factor target holds valid per-light visibility slices and the
/// forward should sample (bilateral-upsample) it. When clear (legacy PRL / no
/// SDF atlas) the forward skips the upsample and per-light visibility defaults
/// to fully lit. The per-light slices (R/G/B/A) are read directly via
/// `slice_for_visibility`; they are not individually flag-gated.
pub const SDF_SHADOW_FLAG_ATLAS_PRESENT: u32 = 1 << 0;

/// Bit 0 of `Uniforms.spec_shadowmask_flags` (bytes 124..128): the dev toggle
/// forcing every static specular owner's mask visibility to 1.0.
pub const SPEC_SHADOWMASK_FLAG_FORCE_ONE: u32 = 1 << 0;
/// Bit 1 of `Uniforms.spec_shadowmask_flags`: id 42's mask pool is bound, so
/// face owners have a mask to read. Load-fixed. Clear for a level without id
/// 42, a mask pool the renderer refused, and placeholder mode; the forward
/// pass then adds no static non-SDF world specular and no union subtraction.
pub const SPEC_SHADOWMASK_FLAG_MASK_PRESENT: u32 = 1 << 1;
/// Bit 2 of `Uniforms.spec_shadowmask_flags`: the mod's specular style is
/// smooth, so world static specular evaluates every input per fragment. Clear
/// is the default pixel style, one highlight point per albedo texel
/// (`rendering_pipeline.md` §4, Texel-centre highlight).
pub const SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH: u32 = 1 << 2;

/// The mod's specular style (`render.specular.style`), renderer vocabulary.
/// The app maps the mod profile onto it at one chokepoint; the renderer keeps
/// it in boot state, and every frame writes it into forward's per-frame
/// uniform and picks the mover's beauty pipeline by it
/// (`rendering_pipeline.md` §4, Texel-centre highlight).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SpecularStyle {
    /// One highlight point per albedo texel. The default, and frame
    /// capture's unless its scene says otherwise.
    #[default]
    Pixel,
    /// Every highlight input per fragment.
    Smooth,
}

impl SpecularStyle {
    /// Every style.
    pub const ALL: [Self; 2] = [Self::Pixel, Self::Smooth];

    /// This style's bits in `Uniforms.spec_shadowmask_flags`.
    pub const fn forward_flag_bits(self) -> u32 {
        match self {
            Self::Pixel => 0,
            Self::Smooth => SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH,
        }
    }
}

/// Debug selector for the SDF shadow path: panel-only dropdown, encoded into
/// the per-frame uniform.
///
/// - `On` applies the per-light SDF visibility multiply normally (gated on the
///   atlas-present flag, `SDF_SHADOW_FLAG_ATLAS_PRESENT`).
/// - `Off` forces per-light SDF visibility to 1.0 (no SDF factor applied).
///   Shadow-map (enemy) shadows are unaffected — they don't run through the SDF
///   multiply in the first place.
/// - `Visualize` replaces the shaded fragment color with a grayscale view of
///   the per-light slice 0 (R channel) shadow factor — interpretable for
///   spotting artifacts without needing a separate march-step heatmap binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
#[repr(u32)]
pub enum SdfShadowMode {
    On = 0,
    Off = 1,
    Visualize = 2,
    // TEMP DEBUG: SDF shadow path visualization. Encodes the per-pixel OUTCOME
    // of the primary (slot 0) light's `trace_shadow` as an RGB code instead of a
    // visibility float, displayed directly (no bilateral upsample). Diagnostic
    // only — remove with the rest of the `// TEMP DEBUG:` markers.
    VisualizeDebugPaths = 3,
    // TEMP DEBUG: SDF shadow path visualization. Encodes the reconstructed
    // GEOMETRIC SURFACE NORMAL (the exact `reconstruct_normal` result the
    // normal-offset shadow fix marches from) as RGB = normal*0.5+0.5, displayed
    // directly (no bilateral upsample). Lets us confirm the reconstructed normal
    // is sane at edges/corners vs garbage. Diagnostic only — remove with the
    // rest of the `// TEMP DEBUG:` markers.
    VisualizeNormals = 4,
    // Visualizes the static-light shadowmask world-receipt union subtraction
    // magnitude. Normal mode still applies the production subtraction.
    ShadowmaskUnion = 5,
    // Visualizes entity-only pool visibility for promoted static lights on world
    // receivers. The forward shader chooses the minimum across covering lights.
    ShadowmaskRawPoolVisibility = 6,
}

impl SdfShadowMode {
    /// All variants in display order. Used by the debug UI dropdown.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub const ALL_VARIANTS: [SdfShadowMode; 7] = [
        SdfShadowMode::On,
        SdfShadowMode::Off,
        SdfShadowMode::Visualize,
        // TEMP DEBUG: SDF shadow path visualization.
        SdfShadowMode::VisualizeDebugPaths,
        // TEMP DEBUG: SDF shadow path visualization.
        SdfShadowMode::VisualizeNormals,
        SdfShadowMode::ShadowmaskUnion,
        SdfShadowMode::ShadowmaskRawPoolVisibility,
    ];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            SdfShadowMode::On => "On",
            SdfShadowMode::Off => "Off",
            SdfShadowMode::Visualize => "Visualize",
            // TEMP DEBUG: SDF shadow path visualization.
            SdfShadowMode::VisualizeDebugPaths => "Visualize: debug paths",
            // TEMP DEBUG: SDF shadow path visualization.
            SdfShadowMode::VisualizeNormals => "Visualize: normals",
            SdfShadowMode::ShadowmaskUnion => "Visualize: shadowmask union",
            SdfShadowMode::ShadowmaskRawPoolVisibility => "Visualize: entity-only pool visibility",
        }
    }
}

/// Dev-tools-only gates for independently viewing the terms that light a
/// surface. Bit 7 remains reserved: emissive lights only their own material
/// and is intentionally outside this instrument. Bit 8 is the first term added
/// above that reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct LightTermMask(u32);

impl LightTermMask {
    pub const AMBIENT_FLOOR: Self = Self(1 << 0);
    pub const INDIRECT_STATIC: Self = Self(1 << 1);
    pub const INDIRECT_ANIMATED: Self = Self(1 << 2);
    pub const BAKED_DIRECT_STATIC: Self = Self(1 << 3);
    pub const BAKED_DIRECT_ANIMATED: Self = Self(1 << 4);
    pub const DYNAMIC_DIRECT: Self = Self(1 << 5);
    pub const SPECULAR: Self = Self(1 << 6);
    /// Surface Depth ambient occlusion on the SH INDIRECT term.
    ///
    /// Bit 8, skipping the reserved emissive bit 7. It gets a bit of its own so
    /// the self-occlusion the DDA derives can be toggled in isolation from the
    /// indirect term it modulates — the two are separate facts (`INDIRECT_*`
    /// owns the probe lookup, this owns the receiver's own cobblestone-scale
    /// geometry, which no probe at ~1 m spacing can know).
    pub const DEPTH_AMBIENT_OCCLUSION: Self = Self(1 << 8);

    /// Every wired term. Bit 7 is reserved for the intentionally unwired
    /// emissive category and must not be included here.
    pub const ALL: Self = Self(0x17F);

    /// Terms in diagnostics display order.
    pub const ALL_TERMS: [Self; 8] = [
        Self::AMBIENT_FLOOR,
        Self::INDIRECT_STATIC,
        Self::INDIRECT_ANIMATED,
        Self::BAKED_DIRECT_STATIC,
        Self::BAKED_DIRECT_ANIMATED,
        Self::DYNAMIC_DIRECT,
        Self::SPECULAR,
        Self::DEPTH_AMBIENT_OCCLUSION,
    ];

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn contains(self, term: Self) -> bool {
        self.0 & term.0 != 0
    }

    pub fn set_enabled(&mut self, term: Self, enabled: bool) {
        if enabled {
            self.0 |= term.0;
        } else {
            self.0 &= !term.0;
        }
    }

    pub const fn label(self) -> &'static str {
        match self.0 {
            0x01 => "Ambient floor",
            0x02 => "Indirect — static",
            0x04 => "Indirect — animated",
            0x08 => "Baked direct — static",
            0x10 => "Baked direct — animated",
            0x20 => "Dynamic direct",
            0x40 => "Specular",
            0x100 => "Surface depth AO",
            _ => "Unknown lighting term",
        }
    }
}

impl Default for LightTermMask {
    fn default() -> Self {
        Self::ALL
    }
}

/// Level-load-fixed interpretation of the `has_scatter` ABI word. Both real
/// resource modes stay nonzero so existing availability checks remain valid.
/// `Unavailable` billboards take no baked direct light: scatter is their only
/// baked direct, with no second path behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum BillboardScatterMode {
    Unavailable = 0,
    StaticBase = 1,
    ComposedAnimated = 2,
}

impl BillboardScatterMode {
    pub const fn is_available(self) -> bool {
        !matches!(self, Self::Unavailable)
    }

    /// CPU mirror of the billboard shader's baked-direct mask gate.
    pub const fn light_term_enabled(self, mask: LightTermMask) -> bool {
        match self {
            Self::Unavailable => false,
            Self::StaticBase => mask.contains(LightTermMask::BAKED_DIRECT_STATIC),
            Self::ComposedAnimated => {
                mask.contains(LightTermMask::BAKED_DIRECT_STATIC)
                    || mask.contains(LightTermMask::BAKED_DIRECT_ANIMATED)
            }
        }
    }
}

pub struct FrameUniforms {
    pub view_proj: Mat4,
    pub camera_position: Vec3,
    pub ambient_floor: f32,
    pub light_count: u32,
    pub time: f32,
    /// Bits 0..=6 and bit 8 are `LightTermMask`; byte 88..92 is a fixed group-0
    /// ABI slot shared by the renderer and every shader mirror.
    pub light_term_mask: LightTermMask,
    pub indirect_scale: f32,
    /// Bitset of `SDF_SHADOW_FLAG_*` controlling the forward shader's SDF
    /// shadow path. Bit 0 (`SDF_SHADOW_FLAG_ATLAS_PRESENT`) marks a loaded
    /// atlas; when clear, the forward shader treats SDF visibility as fully lit.
    /// Other bits are unused.
    pub sdf_shadow_flags: u32,
    /// `SdfShadowMode` debug selector. Encoded as the enum's `u32` repr; keep
    /// the enum variants above as the source of truth for mode ids. Overlays
    /// the atlas-present flag above: `Off` forces SDF visibility to 1.0;
    /// visualization modes replace the shaded color output with diagnostic
    /// views.
    pub sdf_shadow_mode: SdfShadowMode,
    /// Dev toggle: force per-light SDF visibility to 1.0 in the forward shader.
    /// Drives the "no double-count" visual A/B — with every sdf light fully
    /// lit, the additive per-light diffuse must reproduce the pre-change
    /// render (disjoint sets guarantee no re-weighting). Encoded as a u32
    /// (0 = normal, non-zero = forced) into the uniform's first pad slot.
    pub sdf_force_visibility_one: bool,
    /// Baked direct scale (0..1). Multiplies fluid's direct SH term and the
    /// billboard's direct scatter term (the mesh path reads its own copy from
    /// the group-4 `DynamicDirectParams`). Repurposes the former `_sdf_pad1` slot.
    pub dynamic_direct_scale: f32,
    /// Level-load-fixed billboard scatter resource mode. Zero means the dummy
    /// binding, never read: billboards take no baked direct. Nonzero values
    /// select a real base or composed group-3 texture without changing this
    /// ABI slot.
    pub has_scatter: BillboardScatterMode,
    /// Whether a baked DIRECT SH section is present. Bit 0 retains this flag
    /// at byte 116. The remaining bits carry the raw section-45
    /// `AnimatedBakedLights` tail count so world consumers can skip
    /// the mover-only runtime records without changing the fixed frame-uniform
    /// layout. Owned here (and mirrored in the mesh uniform).
    pub has_direct: bool,
    /// Raw section-45 roster length encoded into bits 1..=31 of the existing
    /// byte-116 `has_direct` word. It is never a radiance scalar.
    pub animated_baked_light_count: u32,
    /// Runtime direct-light records available to dynamic entity consumers.
    /// `light_count` is the dynamic-tier count for the forward world path.
    /// `total_light_count` spans the dynamic prefix, raw Section-45
    /// `AnimatedBakedLights` tail, and selected-static suffix.
    pub total_light_count: u32,
    /// Dev toggle: force static-light shadowmask visibility to 1.0 in the
    /// forward shader. Encoded as [`SPEC_SHADOWMASK_FLAG_FORCE_ONE`] in the
    /// trailing 124..128 uniform word. It affects only world static specular
    /// owners; SDF and dynamic/mover paths have independent visibility.
    pub spec_shadowmask_force_one: bool,
    /// Whether the level's id-42 mask pool is bound. Encoded as
    /// [`SPEC_SHADOWMASK_FLAG_MASK_PRESENT`] in the same word.
    pub static_spec_mask_present: bool,
    /// The mod's specular style. Smooth is encoded as
    /// [`SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH`] in the same word; pixel leaves
    /// it clear.
    pub specular_style: SpecularStyle,
}

/// Group 0 for an SH compose no frame draws from: the animation clock and
/// the light terms, all that the streamed compose shaders read of it.
pub fn compose_uniform_data(time: f32, light_term_mask: LightTermMask) -> [u8; UNIFORM_SIZE] {
    let mut bytes = [0u8; UNIFORM_SIZE];
    bytes[84..88].copy_from_slice(&time.to_ne_bytes());
    bytes[88..92].copy_from_slice(&light_term_mask.bits().to_ne_bytes());
    bytes
}

pub fn build_uniform_data(u: &FrameUniforms) -> [u8; UNIFORM_SIZE] {
    let mut bytes = [0u8; UNIFORM_SIZE];
    let cols = u.view_proj.to_cols_array();
    for (i, val) in cols.iter().enumerate() {
        let off = i * 4;
        bytes[off..off + 4].copy_from_slice(&val.to_ne_bytes());
    }
    bytes[64..68].copy_from_slice(&u.camera_position.x.to_ne_bytes());
    bytes[68..72].copy_from_slice(&u.camera_position.y.to_ne_bytes());
    bytes[72..76].copy_from_slice(&u.camera_position.z.to_ne_bytes());
    bytes[76..80].copy_from_slice(&u.ambient_floor.to_ne_bytes());
    bytes[80..84].copy_from_slice(&u.light_count.to_ne_bytes());
    bytes[84..88].copy_from_slice(&u.time.to_ne_bytes());
    bytes[88..92].copy_from_slice(&u.light_term_mask.bits().to_ne_bytes());
    bytes[92..96].copy_from_slice(&u.indirect_scale.to_ne_bytes());
    bytes[96..100].copy_from_slice(&u.sdf_shadow_flags.to_ne_bytes());
    let mode: u32 = u.sdf_shadow_mode as u32;
    bytes[100..104].copy_from_slice(&mode.to_ne_bytes());
    let force_vis: u32 = u.sdf_force_visibility_one as u32;
    bytes[104..108].copy_from_slice(&force_vis.to_ne_bytes());
    bytes[108..112].copy_from_slice(&u.dynamic_direct_scale.to_ne_bytes());
    let has_scatter: u32 = u.has_scatter as u32;
    bytes[112..116].copy_from_slice(&has_scatter.to_ne_bytes());
    debug_assert!(u.animated_baked_light_count <= u32::MAX >> 1);
    let has_direct_and_animated_tail =
        u32::from(u.has_direct) | (u.animated_baked_light_count << 1);
    bytes[116..120].copy_from_slice(&has_direct_and_animated_tail.to_ne_bytes());
    let total_off = TOTAL_LIGHT_COUNT_OFFSET as usize;
    bytes[total_off..total_off + 4].copy_from_slice(&u.total_light_count.to_ne_bytes());
    let mut spec_shadowmask_flags = 0u32;
    if u.spec_shadowmask_force_one {
        spec_shadowmask_flags |= SPEC_SHADOWMASK_FLAG_FORCE_ONE;
    }
    if u.static_spec_mask_present {
        spec_shadowmask_flags |= SPEC_SHADOWMASK_FLAG_MASK_PRESENT;
    }
    spec_shadowmask_flags |= u.specular_style.forward_flag_bits();
    bytes[124..128].copy_from_slice(&spec_shadowmask_flags.to_ne_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Vec3};

    #[test]
    fn uniform_data_has_correct_size() {
        let data = build_uniform_data(&FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.05,
            light_count: 0,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 1.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: false,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        });
        assert_eq!(data.len(), UNIFORM_SIZE);
    }

    #[test]
    fn light_term_mask_uses_only_the_wired_bits() {
        assert_eq!(LightTermMask::ALL.bits(), 0x17F);
        assert_eq!(LightTermMask::ALL_TERMS.len(), 8);
        // Bit 7 stays reserved for emissive: adding a term must skip it, not
        // consume it.
        assert_eq!(LightTermMask::ALL.bits() & 0x80, 0);
        assert!(LightTermMask::ALL.contains(LightTermMask::DEPTH_AMBIENT_OCCLUSION));
        assert_eq!(
            LightTermMask::DEPTH_AMBIENT_OCCLUSION.label(),
            "Surface depth AO"
        );
        let mut without_ao = LightTermMask::ALL;
        without_ao.set_enabled(LightTermMask::DEPTH_AMBIENT_OCCLUSION, false);
        assert_eq!(without_ao.bits(), 0x7F);
        assert!(without_ao.contains(LightTermMask::INDIRECT_STATIC));
        assert!(LightTermMask::ALL.contains(LightTermMask::AMBIENT_FLOOR));
        assert!(LightTermMask::ALL.contains(LightTermMask::SPECULAR));

        let mut mask = LightTermMask::ALL;
        mask.set_enabled(LightTermMask::DYNAMIC_DIRECT, false);
        assert_eq!(mask.bits(), 0x15F);
        assert!(!mask.contains(LightTermMask::DYNAMIC_DIRECT));
        assert_eq!(
            LightTermMask::BAKED_DIRECT_ANIMATED.label(),
            "Baked direct — animated"
        );
    }

    #[test]
    fn billboard_scatter_mode_distinguishes_static_base_from_composed_texture() {
        // Regression: a 47-only resource used animated-direct's bit as an
        // accidental alternate gate for its immutable static base.
        let mut animated_only = LightTermMask::ALL;
        animated_only.set_enabled(LightTermMask::BAKED_DIRECT_STATIC, false);

        assert!(!BillboardScatterMode::Unavailable.is_available());
        assert!(!BillboardScatterMode::Unavailable.light_term_enabled(animated_only));
        assert!(BillboardScatterMode::StaticBase.is_available());
        assert!(
            !BillboardScatterMode::StaticBase.light_term_enabled(animated_only),
            "a 47-only base must stay dark when static direct is disabled"
        );
        assert!(BillboardScatterMode::ComposedAnimated.is_available());
        assert!(
            BillboardScatterMode::ComposedAnimated.light_term_enabled(animated_only),
            "a composed 47+48 texture must remain visible under the animated-only mask"
        );
    }

    #[test]
    fn uniform_data_encodes_scatter_modes_in_the_existing_has_scatter_word() {
        let mut uniforms = FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 1.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: false,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        };
        assert_eq!(
            u32::from_ne_bytes(build_uniform_data(&uniforms)[112..116].try_into().unwrap()),
            0
        );
        uniforms.has_scatter = BillboardScatterMode::StaticBase;
        assert_eq!(
            u32::from_ne_bytes(build_uniform_data(&uniforms)[112..116].try_into().unwrap()),
            1
        );
        uniforms.has_scatter = BillboardScatterMode::ComposedAnimated;
        assert_eq!(
            u32::from_ne_bytes(build_uniform_data(&uniforms)[112..116].try_into().unwrap()),
            2
        );
    }

    #[test]
    fn uniform_data_encodes_sdf_shadow_flags_at_correct_offset() {
        let data = build_uniform_data(&FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: SDF_SHADOW_FLAG_ATLAS_PRESENT,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 0.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: false,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        });
        let flags = u32::from_ne_bytes(data[96..100].try_into().unwrap());
        assert_eq!(flags, SDF_SHADOW_FLAG_ATLAS_PRESENT);
        assert_eq!(
            u32::from_ne_bytes(data[100..104].try_into().unwrap()),
            SdfShadowMode::On as u32,
        );
        assert!(data[104..128].iter().all(|&b| b == 0));
    }

    #[test]
    fn uniform_data_encodes_sdf_force_visibility_one_at_correct_offset() {
        for (force, expected) in [(false, 0u32), (true, 1u32)] {
            let data = build_uniform_data(&FrameUniforms {
                view_proj: Mat4::IDENTITY,
                camera_position: Vec3::ZERO,
                ambient_floor: 0.0,
                light_count: 0,
                time: 0.0,
                light_term_mask: LightTermMask::ALL,
                indirect_scale: 1.0,
                sdf_shadow_flags: 0,
                sdf_shadow_mode: SdfShadowMode::On,
                sdf_force_visibility_one: force,
                dynamic_direct_scale: 0.0,
                has_scatter: BillboardScatterMode::Unavailable,
                has_direct: false,
                animated_baked_light_count: 0,
                total_light_count: 0,
                spec_shadowmask_force_one: false,
                static_spec_mask_present: false,
                specular_style: SpecularStyle::Pixel,
            });
            assert_eq!(
                u32::from_ne_bytes(data[104..108].try_into().unwrap()),
                expected,
            );
            assert!(data[120..128].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn uniform_data_encodes_spec_shadowmask_force_one_at_correct_offset() {
        let data = build_uniform_data(&FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 0.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: true,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        });

        assert_eq!(
            u32::from_ne_bytes(data[124..128].try_into().unwrap()),
            SPEC_SHADOWMASK_FLAG_FORCE_ONE,
        );
    }

    #[test]
    fn uniform_data_encodes_the_static_spec_mask_present_bit_beside_force_one() {
        let uniforms = |force: bool, present: bool| FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 0.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: force,
            static_spec_mask_present: present,
            specular_style: SpecularStyle::Pixel,
        };
        let baseline = build_uniform_data(&uniforms(false, false));
        for (force, present, expected) in [
            (false, false, 0),
            (true, false, SPEC_SHADOWMASK_FLAG_FORCE_ONE),
            (false, true, SPEC_SHADOWMASK_FLAG_MASK_PRESENT),
            (
                true,
                true,
                SPEC_SHADOWMASK_FLAG_FORCE_ONE | SPEC_SHADOWMASK_FLAG_MASK_PRESENT,
            ),
        ] {
            let data = build_uniform_data(&uniforms(force, present));
            assert_eq!(
                u32::from_ne_bytes(data[124..128].try_into().unwrap()),
                expected,
                "force {force}, present {present}"
            );
            assert_eq!(
                data[..124],
                baseline[..124],
                "the mask word owns only bytes 124..128"
            );
        }
    }

    // The specular style rides bit 2 of the trailing mask word,
    // beside force-one and mask-present and independent of both; the uniform
    // stays 128 bytes and pixel leaves every byte as before the style existed.
    #[test]
    fn uniform_data_encodes_the_specular_style_as_bit_two_of_the_mask_word() {
        let uniforms = |force: bool, present: bool, style: SpecularStyle| FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 0.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: force,
            static_spec_mask_present: present,
            specular_style: style,
        };
        assert_eq!(UNIFORM_SIZE, 128);
        assert_eq!(SpecularStyle::default(), SpecularStyle::Pixel);
        for force in [false, true] {
            for present in [false, true] {
                let pixel = build_uniform_data(&uniforms(force, present, SpecularStyle::Pixel));
                let smooth = build_uniform_data(&uniforms(force, present, SpecularStyle::Smooth));
                let word = |data: &[u8; UNIFORM_SIZE]| {
                    u32::from_ne_bytes(data[124..128].try_into().unwrap())
                };
                assert_eq!(word(&pixel) & SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH, 0);
                assert_eq!(
                    word(&smooth),
                    word(&pixel) | SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH,
                    "force {force}, present {present}: smooth adds bit 2 alone"
                );
                assert_eq!(smooth[..124], pixel[..124], "the style owns bit 2 only");
            }
        }
        // The style bit is distinct from the load-fixed and dev bits.
        assert_eq!(
            SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH
                & (SPEC_SHADOWMASK_FLAG_FORCE_ONE | SPEC_SHADOWMASK_FLAG_MASK_PRESENT),
            0
        );
    }

    // Pixel is a zero forward word, so a zeroed group 0 reads the default;
    // smooth sets forward's smooth marker.
    #[test]
    fn every_specular_style_encodes_its_forward_bit() {
        for style in SpecularStyle::ALL {
            let forward = match style {
                SpecularStyle::Pixel => 0,
                SpecularStyle::Smooth => SPEC_SHADOWMASK_FLAG_STYLE_SMOOTH,
            };
            assert_eq!(style.forward_flag_bits(), forward, "{style:?}");
        }
    }

    #[test]
    fn sdf_shadow_mode_round_trips_through_uniform() {
        for mode in SdfShadowMode::ALL_VARIANTS {
            let data = build_uniform_data(&FrameUniforms {
                view_proj: Mat4::IDENTITY,
                camera_position: Vec3::ZERO,
                ambient_floor: 0.0,
                light_count: 0,
                time: 0.0,
                light_term_mask: LightTermMask::ALL,
                indirect_scale: 1.0,
                sdf_shadow_flags: 0,
                sdf_shadow_mode: mode,
                sdf_force_visibility_one: false,
                dynamic_direct_scale: 0.0,
                has_scatter: BillboardScatterMode::Unavailable,
                has_direct: false,
                animated_baked_light_count: 0,
                total_light_count: 0,
                spec_shadowmask_force_one: false,
                static_spec_mask_present: false,
                specular_style: SpecularStyle::Pixel,
            });
            let decoded = u32::from_ne_bytes(data[100..104].try_into().unwrap());
            assert_eq!(decoded, mode as u32);
            assert!(data[120..128].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn shadowmask_raw_pool_visibility_mode_uses_next_uniform_discriminant() {
        let data = build_uniform_data(&FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::ShadowmaskRawPoolVisibility,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 0.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: false,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        });

        assert_eq!(SdfShadowMode::ShadowmaskRawPoolVisibility as u32, 6);
        assert_eq!(u32::from_ne_bytes(data[100..104].try_into().unwrap()), 6);
    }

    #[test]
    fn uniform_data_keeps_mask_and_retired_tail_pad_at_fixed_group_zero_offsets() {
        let mut light_term_mask = LightTermMask::ALL;
        light_term_mask.set_enabled(LightTermMask::DYNAMIC_DIRECT, false);
        let data = build_uniform_data(&FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: 1.5,
            light_term_mask,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 0.25,
            has_scatter: BillboardScatterMode::StaticBase,
            has_direct: true,
            animated_baked_light_count: 3,
            total_light_count: 11,
            spec_shadowmask_force_one: false,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        });
        let scale = f32::from_ne_bytes(data[108..112].try_into().unwrap());
        assert!((scale - 0.25).abs() < 1e-6);
        assert_eq!(
            u32::from_ne_bytes(data[88..92].try_into().unwrap()),
            light_term_mask.bits(),
            "LightTermMask must remain at the fixed group-0 88..92 ABI slot",
        );
        let compose = compose_uniform_data(1.5, light_term_mask);
        assert_eq!(
            compose[84..92],
            data[84..92],
            "an SH compose reads its clock and terms where a frame's are",
        );
        assert_eq!(u32::from_ne_bytes(data[112..116].try_into().unwrap()), 1);
        assert_eq!(
            u32::from_ne_bytes(data[116..120].try_into().unwrap()),
            7,
            "byte 116 retains direct-present at bit 0 and carries a three-row raw animated tail in bits 1..31",
        );
        assert_eq!(u32::from_ne_bytes(data[120..124].try_into().unwrap()), 11);
        assert!(data[124..128].iter().all(|&b| b == 0));
    }

    #[test]
    fn uniform_data_encodes_view_proj_camera_and_lighting_fields() {
        let camera = Vec3::new(10.0, 20.0, 30.0);
        let ambient_floor = 0.125_f32;
        let light_count = 7_u32;
        let indirect_scale = 0.5_f32;
        let data = build_uniform_data(&FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: camera,
            ambient_floor,
            light_count,
            time: 0.0,
            light_term_mask: LightTermMask::ALL,
            indirect_scale,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 1.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: light_count,
            spec_shadowmask_force_one: false,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        });

        let mut floats = Vec::new();
        for chunk in data.as_chunks::<4>().0.iter().take(16) {
            floats.push(f32::from_ne_bytes(*chunk));
        }
        let identity = Mat4::IDENTITY.to_cols_array();
        for i in 0..16 {
            assert!((floats[i] - identity[i]).abs() < 1e-6);
        }

        assert_eq!(f32::from_ne_bytes(data[64..68].try_into().unwrap()), 10.0);
        assert_eq!(f32::from_ne_bytes(data[68..72].try_into().unwrap()), 20.0);
        assert_eq!(f32::from_ne_bytes(data[72..76].try_into().unwrap()), 30.0);
        assert!(
            (f32::from_ne_bytes(data[76..80].try_into().unwrap()) - ambient_floor).abs() < 1e-6
        );
        assert_eq!(
            u32::from_ne_bytes(data[80..84].try_into().unwrap()),
            light_count,
        );
        assert_eq!(f32::from_ne_bytes(data[84..88].try_into().unwrap()), 0.0);
        assert_eq!(
            u32::from_ne_bytes(data[88..92].try_into().unwrap()),
            LightTermMask::ALL.bits(),
            "light-term mask must retain the group-0 88..92 ABI slot",
        );
        assert!(
            (f32::from_ne_bytes(data[92..96].try_into().unwrap()) - indirect_scale).abs() < 1e-6
        );
    }

    #[test]
    fn uniform_data_encodes_script_time_as_gpu_time_field() {
        let script_time = 3.75_f32;
        let data = build_uniform_data(&FrameUniforms {
            view_proj: Mat4::IDENTITY,
            camera_position: Vec3::ZERO,
            ambient_floor: 0.0,
            light_count: 0,
            time: script_time,
            light_term_mask: LightTermMask::ALL,
            indirect_scale: 1.0,
            sdf_shadow_flags: 0,
            sdf_shadow_mode: SdfShadowMode::On,
            sdf_force_visibility_one: false,
            dynamic_direct_scale: 1.0,
            has_scatter: BillboardScatterMode::Unavailable,
            has_direct: false,
            animated_baked_light_count: 0,
            total_light_count: 0,
            spec_shadowmask_force_one: false,
            static_spec_mask_present: false,
            specular_style: SpecularStyle::Pixel,
        });
        let t = f32::from_ne_bytes(data[84..88].try_into().unwrap());
        assert!((t - script_time).abs() < 1e-6);
    }
}
