// Material derivation from texture name prefixes.
// See: context/lib/resource_management.md §3

use std::collections::HashSet;

/// Surface material type derived from texture name prefix.
/// Rendering consumes each variant's shininess and Surface Depth. Glow strength
/// is not a prefix property: it is baked per texture ([`TextureMaterial`]).
/// Gameplay and audio hooks such as footsteps, impacts, ricochets, and decals
/// remain future consumers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    Metal,
    Concrete,
    Grate,
    Glass,
    Wood,
    Default,
}

/// One world texture as the renderer binds it: the material its name's prefix
/// derives, the glow strength the level baked for it (PRL Emissive, id 60;
/// `resource_management.md` §4.5) and whether the level baked it cutout or
/// translucent (id 64, §4.8; never both). No baked value derives from the name:
/// the bake and the runtime read one record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureMaterial {
    pub material: Material,
    pub emissive_strength: f32,
    pub cutout: bool,
    pub translucent: bool,
}

/// The fade distance of a see-through texture, in metres: none any view
/// reaches, so only the screen-space LOD fade flattens it. Finite, and small
/// enough that the player's range multiplier leaves it finite, because the
/// shader divides by a fraction of it.
pub const SURFACE_DEPTH_SEE_THROUGH_FADE_METERS: f32 = 1.0e6;

impl TextureMaterial {
    /// The default material, glowing nothing: a texture past the level's table.
    pub const DEFAULT: Self = Self {
        material: Material::Default,
        emissive_strength: 0.0,
        cutout: false,
        translucent: false,
    };

    /// Surface Depth tuning: the prefix's, with two exceptions the level's class
    /// decides.
    ///
    /// Translucent `glass` carves. A pane drawn solid is flat by intent; drawn
    /// see-through, its height map is cracks and etching, and they are cut one
    /// texel deep.
    ///
    /// A see-through texture never fades by distance. Fading an opaque carve
    /// moves shading by a texel or so. Fading a hole's walls uncovers what is
    /// behind them, a whole hole at a time, and how far off that shows varies
    /// with the gap, the depth and the slant. The LOD fade waits until the
    /// texels themselves are small on screen, whatever those are.
    pub fn surface_depth(self) -> SurfaceDepth {
        let depth = if self.material == Material::Glass && self.translucent {
            Self::TRANSLUCENT_GLASS_DEPTH
        } else {
            self.material.surface_depth()
        };
        if !depth.is_enabled() || !(self.cutout || self.translucent) {
            return depth;
        }
        SurfaceDepth {
            fade_distance_meters: SURFACE_DEPTH_SEE_THROUGH_FADE_METERS,
            ..depth
        }
    }

    const TRANSLUCENT_GLASS_DEPTH: SurfaceDepth = SurfaceDepth {
        depth_meters: if surface_depth_is_texel_relative() {
            1.0
        } else {
            0.005
        },
        quantize_levels: 1,
        max_steps: 32,
        fade_distance_meters: SURFACE_DEPTH_SEE_THROUGH_FADE_METERS,
    };
}

/// Per-material property flags. Later phases consume these to drive
/// rendering and audio behaviors.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaterialProperties {
    /// Projectiles bounce off this surface with ricochet sounds.
    pub ricochet: bool,
}

/// Surface Depth (texel-space parallax) tuning for one material prefix.
///
/// Prefix-driven exactly like [`Material::shininess`].
///
/// `depth_meters` carries whichever unit [`SURFACE_DEPTH_TEXEL_MODE`] selects,
/// and the two readings trade against each other rather than one being right.
///
/// METERS makes the carve a WORLD distance. Brush UV scale is set
/// per-face in TrenchBroom and is unconstrained, so the same material keeps the
/// same physical depth however a mapper scaled the face — a stone is a stone.
/// The cost is that the number of TEXELS that depth spans varies with
/// resolution and scale, and the march's step budget has to absorb it.
///
/// TEXELS — the shipped default — makes the carve a fixed depth in the albedo
/// lattice instead. That is
/// the lattice the retro look is built on, so edges land on it by construction,
/// and the march's worst case stops depending on resolution or brush scale. The
/// cost is the mirror image: the same material carves a different physical
/// depth on differently scaled brushes.
///
/// Either way the shader works in meters internally, converting per fragment
/// from `dpdx(world_position) / dpdx(uv)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceDepth {
    /// The relief's reach in EACH direction from the polygon plane: a
    /// fully-black `_h` texel sinks this far below it, a fully-white one rises
    /// 127/128 of it above (mid-gray `#808080` is the plane). Meters, or a
    /// count of albedo texels — see [`SURFACE_DEPTH_TEXEL_MODE`]. `0.0`
    /// disables the effect for this material in either unit.
    pub depth_meters: f32,
    /// Terraces PER DIRECTION for the in-shader quantization of the signed
    /// height fraction `s`: `floor(s * levels + 0.5) / levels`. `0` leaves the
    /// stored 8-bit value untouched. This is an aesthetic dial: fewer levels
    /// read as larger, more deliberately retro terraces. The DDA is exact
    /// either way — exactness comes from the field being constant per texel,
    /// not from the value being quantized.
    pub quantize_levels: u32,
    /// Hard cap on texels the view-ray DDA may walk. Grazing angles traverse
    /// many texels per fragment; this is the per-fragment budget, not a
    /// quality knob. Sized for the full signed span — up to twice the depth —
    /// and never above 255, the width of its packed field.
    pub max_steps: u32,
    /// Distance in meters at which the effect has faded fully flat. Beyond it
    /// the march is skipped entirely. Also a straight perf win: at range the
    /// texels are sub-pixel and the parallax is invisible.
    pub fade_distance_meters: f32,
}

/// Which unit `SurfaceDepth::depth_meters` carries. **This is the switch.**
///
/// `0` — METERS. The authored depth is a world-space distance, straight
/// through to the shader. A 2048px texture on a small brush carves far more
/// texels than a 256px one on a large brush, and the step budget has to absorb
/// the difference.
///
/// `1` — TEXELS. The authored depth is a count of albedo texels, converted to
/// meters per-fragment from that fragment's own texel rate. The carve is then a
/// fixed depth in the texel lattice the retro look is built on, independent of
/// texture resolution and brush scale. Horizontal travel through the carve
/// works out to `N * tan(theta)` texels with the rate cancelling, so the march's
/// worst case stops depending on either.
///
/// Flipping this selects the matching table in [`Material::surface_depth`] and
/// the matching cap in `SurfaceDepthUniform::resolve`. The shader mirrors it as
/// `SURFACE_DEPTH_TEXEL_MODE` in `surface_depth.wgsl`, pinned by
/// `shader_constants_match_the_cpu_reference` — change one and that test fails
/// rather than the two silently disagreeing.
pub const SURFACE_DEPTH_TEXEL_MODE: u32 = 1;

/// Whether the authored depth is a texel count rather than meters.
pub const fn surface_depth_is_texel_relative() -> bool {
    SURFACE_DEPTH_TEXEL_MODE == 1
}

/// Hard ceiling on an authored depth in METERS, in each direction.
///
/// This bounds how far the SHADED surface may sit from the real one, above or
/// below. Collision still uses the true plane, so the ceiling is the budget for
/// how much visual/physical mismatch the look is worth. Past it a sink stops
/// reading as relief and starts reading as a hole, and a raise starts visibly
/// floating free of the polygon edges.
///
/// Tuned by eye on hardware, not derived. In TEXEL mode this is also the only
/// bound on the resolved depth, since the authored cap is a texel count there
/// and the per-fragment divide by the texel rate can turn a legal count into an
/// arbitrarily deep carve on a coarsely-scaled face.
pub const SURFACE_DEPTH_MAX_METERS: f32 = 0.2;

/// Hard ceiling on an authored depth in TEXELS, in each direction.
///
/// Horizontal travel through the relief is up to `2N * tan(theta)` texels (the
/// signed span is twice the depth), so 32 is already far past what any shipped
/// step budget resolves at a grazing angle.
pub const SURFACE_DEPTH_MAX_TEXELS: f32 = 32.0;

/// The ceiling for whichever unit [`SURFACE_DEPTH_TEXEL_MODE`] selects.
///
/// Capping a texel count at the METERS ceiling would shrink every relief by the
/// ratio between the two ceilings — 120x for Concrete's 6, 40x for a 2 — with no
/// error at all, which is the quiet failure this exists to prevent. So the cap
/// and the unit are chosen together, in one place.
pub const fn surface_depth_max_authored() -> f32 {
    if surface_depth_is_texel_relative() {
        SURFACE_DEPTH_MAX_TEXELS
    } else {
        SURFACE_DEPTH_MAX_METERS
    }
}

impl SurfaceDepth {
    /// The flat material: no relief, no march, byte-identical shading to the
    /// pre-Surface-Depth path.
    pub const FLAT: Self = Self {
        depth_meters: 0.0,
        quantize_levels: 0,
        max_steps: 0,
        fade_distance_meters: 0.0,
    };

    /// Whether this material asks for any relief at all.
    pub const fn is_enabled(self) -> bool {
        self.depth_meters > 0.0
    }
}

impl Material {
    /// Blinn-Phong specular exponent for this material.
    ///
    /// Compile-time constant per variant; defaults chosen for the retro
    /// aesthetic (punchy highlights, not physically-based). Range
    /// [1.0, 256.0]. Matte surfaces get a low exponent (broad highlight);
    /// glossy metals get a high exponent (tight highlight).
    pub fn shininess(self) -> f32 {
        match self {
            Material::Metal => 64.0,
            Material::Glass => 96.0,
            Material::Wood => 16.0,
            Material::Concrete => 4.0,
            Material::Grate => 8.0,
            Material::Default => 32.0,
        }
    }

    /// Surface Depth tuning for this material prefix.
    ///
    /// Depths are chosen against the aesthetic, not a measurement: cobblestone
    /// and pavement (`concrete`) reach the furthest because that is the look the
    /// feature exists for; panel and plank seams are shallow; `glass` is flat
    /// because a relief on a pane reads as a defect.
    ///
    /// Every `max_steps` is sized for the signed span: the depth applies in
    /// each direction, so a full-range map spans twice its depth, and its
    /// grazing-angle travel grows with it.
    ///
    /// A material whose baked `.prm` has no height sibling stays flat whatever
    /// this returns — the bind group clears the has-depth flag (see
    /// `postretro_render_cpu::surface_depth`).
    pub fn surface_depth(self) -> SurfaceDepth {
        if surface_depth_is_texel_relative() {
            return self.surface_depth_texels();
        }
        self.surface_depth_meters()
    }

    /// Carve tuning when depth is authored in TEXELS.
    ///
    /// Tuned by eye against `campaign-test.map`, not converted from the meters
    /// table — the conversion assumed ~512 texels/m and the shipped stone turned
    /// out to sit well below that, so a direct re-expression carved far deeper
    /// than the meters table ever did.
    ///
    /// Concrete's 6 is what a since-retired quality tier was
    /// *effectively* producing and what read best: that tier never reduced
    /// depth, it capped the budget at 8 steps, and
    /// a carve `N` texels deep needs `N * tan(theta)` texels of travel — so past
    /// ~39 degrees off normal the march ran out and resolved short, at roughly
    /// `8 / tan(theta)` texels. Over a typical floor view that landed around 4-7.
    /// Authoring that depth directly gets the same look at every angle instead of
    /// only where the budget happened to run out.
    ///
    /// `quantize_levels` equals the texel depth so every plateau lands exactly
    /// one texel up or down, which is the terracing the albedo lattice can
    /// express.
    fn surface_depth_texels(self) -> SurfaceDepth {
        match self {
            Material::Concrete => SurfaceDepth {
                depth_meters: 6.0,
                quantize_levels: 6,
                max_steps: 48,
                fade_distance_meters: 14.0,
            },
            Material::Metal => SurfaceDepth {
                depth_meters: 2.0,
                quantize_levels: 2,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
            Material::Grate => SurfaceDepth {
                depth_meters: 3.0,
                quantize_levels: 3,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
            Material::Wood => SurfaceDepth {
                depth_meters: 2.0,
                quantize_levels: 2,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
            Material::Glass => SurfaceDepth::FLAT,
            Material::Default => SurfaceDepth {
                depth_meters: 3.0,
                quantize_levels: 3,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
        }
    }

    /// Carve tuning when depth is authored in METERS.
    fn surface_depth_meters(self) -> SurfaceDepth {
        match self {
            // Cobblestone / pavement: the motivating case. 12 plateaus matches
            // the quantization the texture tool's stone profile authors.
            Material::Concrete => SurfaceDepth {
                depth_meters: 0.020,
                quantize_levels: 12,
                max_steps: 48,
                fade_distance_meters: 14.0,
            },
            // Panel seams and rivets: shallow, tight terracing.
            Material::Metal => SurfaceDepth {
                depth_meters: 0.006,
                quantize_levels: 8,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
            // Open grating reads as depth even at a glance; keep it modest so
            // the carve does not fight the alpha-free retro silhouette.
            Material::Grate => SurfaceDepth {
                depth_meters: 0.010,
                quantize_levels: 6,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
            // Plank gaps.
            Material::Wood => SurfaceDepth {
                depth_meters: 0.008,
                quantize_levels: 8,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
            // Flat by intent, not by omission.
            Material::Glass => SurfaceDepth::FLAT,
            // Unknown prefixes get a conservative carve rather than nothing, so
            // a modder's `_h.png` shows up without needing an engine change.
            Material::Default => SurfaceDepth {
                depth_meters: 0.010,
                quantize_levels: 8,
                max_steps: 32,
                fade_distance_meters: 10.0,
            },
        }
    }

    /// Property flags for this material variant.
    #[allow(dead_code)]
    pub fn properties(self) -> MaterialProperties {
        match self {
            Material::Metal => MaterialProperties { ricochet: true },
            Material::Concrete
            | Material::Grate
            | Material::Glass
            | Material::Wood
            | Material::Default => MaterialProperties { ricochet: false },
        }
    }
}

/// Extract the material prefix from a texture name.
///
/// Texture names may be collection-qualified (e.g.
/// `50-free-textures/concrete_pavement_036`) because TrenchBroom identifies
/// materials by their path relative to the textures root. The collection path
/// is not part of the material identity, so any leading path is stripped (the
/// substring after the last `/` is taken) before deriving the prefix. Forward
/// slashes are the canonical separator at this point; the compiler normalizes
/// backslashes to `/` upstream.
///
/// The prefix is then the first `_`-delimited token of the bare name. If the
/// bare name contains no underscore, the entire bare name is the prefix. Empty
/// names return an empty string.
pub fn parse_prefix(texture_name: &str) -> &str {
    // Strip any leading collection path; the material identity is the bare
    // texture name. `rsplit_once` returns the segment after the last '/'.
    let bare = match texture_name.rsplit_once('/') {
        Some((_, stem)) => stem,
        None => texture_name,
    };
    match bare.split_once('_') {
        Some((prefix, _)) => prefix,
        None => bare,
    }
}

/// Every recognized material prefix, lowercase. Any other prefix is
/// [`Material::Default`]. `tools/texture-tool` derives its default height
/// terraces from the same prefixes; a test in this crate keeps the two tables
/// in step.
pub const MATERIAL_PREFIXES: [(&str, Material); 5] = [
    ("metal", Material::Metal),
    ("concrete", Material::Concrete),
    ("grate", Material::Grate),
    ("glass", Material::Glass),
    ("wood", Material::Wood),
];

/// Look up the material variant for a given prefix string.
fn lookup_material(prefix: &str) -> Option<Material> {
    // Case-insensitive match: texture names from BSP data may vary in case.
    let prefix = prefix.to_lowercase();
    MATERIAL_PREFIXES
        .iter()
        .find(|(name, _)| *name == prefix)
        .map(|&(_, material)| material)
}

/// Derive a material from a texture name. Returns `Material::Default` for
/// unrecognized prefixes.
///
/// Tracks each unique unknown prefix in `warned_prefixes` and returns
/// `Material::Default`. Runtime callers own any warning emission so this leaf
/// crate stays logging-free.
pub fn derive_material(texture_name: &str, warned_prefixes: &mut HashSet<String>) -> Material {
    let prefix = parse_prefix(texture_name);

    match lookup_material(prefix) {
        Some(mat) => mat,
        None => {
            if !prefix.is_empty() {
                warned_prefixes.insert(prefix.to_lowercase());
            }
            Material::Default
        }
    }
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;

    // -- Prefix parsing --

    #[test]
    fn parse_prefix_extracts_first_token() {
        assert_eq!(parse_prefix("metal_floor_01"), "metal");
    }

    #[test]
    fn parse_prefix_single_token_with_no_underscore() {
        assert_eq!(parse_prefix("lava"), "lava");
    }

    #[test]
    fn parse_prefix_empty_name_returns_empty() {
        assert_eq!(parse_prefix(""), "");
    }

    #[test]
    fn parse_prefix_leading_underscore_returns_empty() {
        // Tool textures like "_trigger" have an empty prefix.
        assert_eq!(parse_prefix("_trigger"), "");
    }

    #[test]
    fn parse_prefix_multiple_underscores() {
        assert_eq!(parse_prefix("concrete_wall_03"), "concrete");
    }

    #[test]
    fn parse_prefix_strips_collection_qualifier() {
        // TrenchBroom writes collection-qualified names; the leading path is
        // not part of the material identity.
        assert_eq!(
            parse_prefix("50-free-textures/concrete_pavement_036"),
            "concrete"
        );
        assert_eq!(parse_prefix("metal/floor_01"), "floor");
        assert_eq!(parse_prefix("collection/metal_panel"), "metal");
    }

    #[test]
    fn parse_prefix_root_inclusive_qualifier() {
        // Root-inclusive form (textures/collection/stem) takes the bare stem
        // after the last slash, then its first underscore-token.
        assert_eq!(
            parse_prefix("textures/50-free-textures/wood_planks_02"),
            "wood"
        );
    }

    #[test]
    fn parse_prefix_qualified_no_underscore_uses_bare_name() {
        assert_eq!(parse_prefix("collection/lava"), "lava");
    }

    #[test]
    fn parse_prefix_trailing_slash_returns_empty() {
        // A name ending in '/' has an empty bare segment.
        assert_eq!(parse_prefix("collection/"), "");
    }

    // -- Material lookup --

    #[test]
    fn derive_material_maps_metal_prefix() {
        let mut warned = HashSet::new();
        assert_eq!(
            derive_material("metal_floor_01", &mut warned),
            Material::Metal
        );
    }

    #[test]
    fn derive_material_maps_concrete_prefix() {
        let mut warned = HashSet::new();
        assert_eq!(
            derive_material("concrete_wall_03", &mut warned),
            Material::Concrete
        );
    }

    #[test]
    fn derive_material_maps_grate_prefix() {
        let mut warned = HashSet::new();
        assert_eq!(
            derive_material("grate_walkway_02", &mut warned),
            Material::Grate
        );
    }

    #[test]
    fn derive_material_maps_glass_prefix() {
        let mut warned = HashSet::new();
        assert_eq!(
            derive_material("glass_window_01", &mut warned),
            Material::Glass
        );
    }

    #[test]
    fn derive_material_maps_wood_prefix() {
        let mut warned = HashSet::new();
        assert_eq!(
            derive_material("wood_crate_03", &mut warned),
            Material::Wood
        );
    }

    #[test]
    fn derive_material_unknown_prefix_returns_default() {
        let mut warned = HashSet::new();
        assert_eq!(
            derive_material("brick_wall_01", &mut warned),
            Material::Default
        );
    }

    #[test]
    fn derive_material_case_insensitive() {
        let mut warned = HashSet::new();
        assert_eq!(
            derive_material("Metal_floor_01", &mut warned),
            Material::Metal
        );
        assert_eq!(
            derive_material("GLASS_pane_01", &mut warned),
            Material::Glass
        );
    }

    #[test]
    fn derive_material_no_underscore_uses_full_name_as_prefix() {
        let mut warned = HashSet::new();
        assert_eq!(derive_material("metal", &mut warned), Material::Metal);
    }

    #[test]
    fn derive_material_empty_name_returns_default() {
        let mut warned = HashSet::new();
        assert_eq!(derive_material("", &mut warned), Material::Default);
    }

    // -- Unknown prefix tracking --

    #[test]
    fn derive_material_tracks_unknown_prefix_once() {
        let mut warned = HashSet::new();

        // First call with unknown prefix "brick" should add to warned set.
        derive_material("brick_wall_01", &mut warned);
        assert!(warned.contains("brick"));

        // Second call with same prefix should not add again (set unchanged).
        let count_before = warned.len();
        derive_material("brick_floor_02", &mut warned);
        assert_eq!(warned.len(), count_before);
    }

    #[test]
    fn derive_material_tracks_each_distinct_unknown_prefix() {
        let mut warned = HashSet::new();
        derive_material("brick_wall_01", &mut warned);
        derive_material("tile_floor_01", &mut warned);
        assert_eq!(warned.len(), 2);
        assert!(warned.contains("brick"));
        assert!(warned.contains("tile"));
    }

    #[test]
    fn derive_material_known_prefix_does_not_add_to_warned() {
        let mut warned = HashSet::new();
        derive_material("metal_floor_01", &mut warned);
        assert!(warned.is_empty());
    }

    #[test]
    fn derive_material_leading_underscore_does_not_track_empty_prefix() {
        // Tool textures have empty prefix, which is not tracked.
        let mut warned = HashSet::new();
        derive_material("_trigger", &mut warned);
        assert!(warned.is_empty());
    }

    // -- Material properties --

    #[test]
    fn metal_has_ricochet() {
        assert!(Material::Metal.properties().ricochet);
    }

    // -- Surface Depth --

    #[test]
    fn surface_depth_is_prefix_driven_and_carves_concrete_deepest() {
        let concrete = Material::Concrete.surface_depth();
        assert!(concrete.is_enabled());
        for other in [
            Material::Metal,
            Material::Grate,
            Material::Wood,
            Material::Default,
        ] {
            assert!(
                other.surface_depth().depth_meters < concrete.depth_meters,
                "{other:?} must carve shallower than the cobblestone case"
            );
        }
    }

    /// Flipping the depth unit must not change WHICH materials carve.
    ///
    /// The two tables are hand-maintained in parallel. A material that carves in
    /// one unit and is FLAT in the other would appear or disappear when the
    /// switch moves, which is a change of content rather than a change of unit —
    /// and it would show up as a rendering difference nobody asked for.
    #[test]
    fn both_depth_unit_tables_agree_on_which_materials_carve() {
        for mat in [
            Material::Concrete,
            Material::Metal,
            Material::Grate,
            Material::Wood,
            Material::Glass,
            Material::Default,
        ] {
            let meters = mat.surface_depth_meters();
            let texels = mat.surface_depth_texels();
            assert_eq!(
                meters.is_enabled(),
                texels.is_enabled(),
                "{mat:?} carves in one unit but is flat in the other",
            );
            // The step budget and the fade are costs, not units: converting one
            // to the other must not quietly re-tune them.
            assert_eq!(
                meters.max_steps, texels.max_steps,
                "{mat:?}: the step budget is a cost decision, not a unit decision",
            );
            assert_eq!(
                meters.fade_distance_meters, texels.fade_distance_meters,
                "{mat:?}: the fade distance is in meters in BOTH modes",
            );
        }
    }

    /// Concrete stays the deepest carve in whichever unit is selected.
    #[test]
    fn the_texel_table_keeps_concrete_deepest() {
        let concrete = Material::Concrete.surface_depth_texels();
        assert!(concrete.is_enabled());
        for other in [
            Material::Metal,
            Material::Grate,
            Material::Wood,
            Material::Default,
        ] {
            assert!(
                other.surface_depth_texels().depth_meters < concrete.depth_meters,
                "{other:?} must carve shallower than the cobblestone case in texels too",
            );
        }
    }

    #[test]
    fn glass_is_deliberately_flat() {
        assert_eq!(Material::Glass.surface_depth(), SurfaceDepth::FLAT);
        assert!(!Material::Glass.surface_depth().is_enabled());
    }

    #[test]
    fn glass_carves_one_texel_only_where_it_is_translucent() {
        let texture = |material, translucent| TextureMaterial {
            material,
            translucent,
            ..TextureMaterial::DEFAULT
        };
        assert_eq!(
            texture(Material::Glass, false).surface_depth(),
            SurfaceDepth::FLAT
        );
        assert_eq!(
            texture(Material::Glass, true).surface_depth(),
            SurfaceDepth {
                depth_meters: 1.0,
                quantize_levels: 1,
                max_steps: 32,
                fade_distance_meters: SURFACE_DEPTH_SEE_THROUGH_FADE_METERS,
            }
        );
        assert_eq!(
            TextureMaterial {
                material: Material::Glass,
                cutout: true,
                ..TextureMaterial::DEFAULT
            }
            .surface_depth(),
            SurfaceDepth::FLAT
        );
    }

    // A see-through texture keeps its prefix's carve and never fades it by
    // distance; an opaque one keeps its prefix's fade distance too.
    #[test]
    fn only_a_see_through_texture_drops_its_distance_fade() {
        for material in [
            Material::Metal,
            Material::Concrete,
            Material::Grate,
            Material::Wood,
            Material::Default,
        ] {
            let carve = |cutout, translucent| {
                TextureMaterial {
                    material,
                    emissive_strength: 0.0,
                    cutout,
                    translucent,
                }
                .surface_depth()
            };
            let authored = material.surface_depth();
            assert_eq!(carve(false, false), authored, "{material:?}");
            let see_through = SurfaceDepth {
                fade_distance_meters: SURFACE_DEPTH_SEE_THROUGH_FADE_METERS,
                ..authored
            };
            assert_eq!(carve(true, false), see_through, "{material:?}");
            assert_eq!(carve(false, true), see_through, "{material:?}");
        }
    }

    /// Both tables, not just the active one. The inactive table is invisible to
    /// every other test in this module, so without this a bad edit to it sits
    /// dormant until someone flips the switch.
    #[test]
    #[allow(clippy::type_complexity)]
    fn every_carving_material_in_either_unit_bounds_its_march() {
        let tables: [(fn(Material) -> SurfaceDepth, f32, &str); 2] = [
            (
                Material::surface_depth_meters,
                SURFACE_DEPTH_MAX_METERS,
                "meters",
            ),
            (
                Material::surface_depth_texels,
                SURFACE_DEPTH_MAX_TEXELS,
                "texels",
            ),
        ];
        for (table, ceiling, unit) in tables {
            let mut deepest = 0.0f32;
            for mat in [
                Material::Metal,
                Material::Concrete,
                Material::Grate,
                Material::Wood,
                Material::Glass,
                Material::Default,
            ] {
                let depth = table(mat);
                if !depth.is_enabled() {
                    continue;
                }
                assert!(
                    depth.depth_meters <= ceiling,
                    "{mat:?}: {} {unit} exceeds the {unit} ceiling of {ceiling}",
                    depth.depth_meters,
                );
                assert!(depth.max_steps >= 1, "{mat:?} ({unit}): needs a DDA step");
                // The packed march word gives the cap one byte.
                assert!(
                    depth.max_steps <= u32::from(u8::MAX),
                    "{mat:?} ({unit}): {} steps overflow the packed byte",
                    depth.max_steps,
                );
                assert!(
                    depth.fade_distance_meters > 0.0,
                    "{mat:?} ({unit}): needs a finite fade distance",
                );
                deepest = deepest.max(depth.depth_meters);
            }
            // Concrete is the motivating case in whichever unit is authored.
            assert_eq!(
                table(Material::Concrete).depth_meters,
                deepest,
                "the cobblestone case must be the deepest carve in {unit}",
            );
        }
    }

    /// The texel table's own stated invariant: one plateau per texel of depth.
    #[test]
    fn the_texel_table_puts_one_quantize_plateau_per_texel() {
        for mat in [
            Material::Metal,
            Material::Concrete,
            Material::Grate,
            Material::Wood,
            Material::Default,
        ] {
            let depth = Material::surface_depth_texels(mat);
            assert_eq!(
                depth.quantize_levels as f32, depth.depth_meters,
                "{mat:?}: the texel table documents one plateau per texel of depth",
            );
        }
    }

    #[test]
    fn every_carving_material_bounds_its_march() {
        for mat in [
            Material::Metal,
            Material::Concrete,
            Material::Grate,
            Material::Wood,
            Material::Glass,
            Material::Default,
        ] {
            let depth = mat.surface_depth();
            if !depth.is_enabled() {
                continue;
            }
            assert!(
                depth.max_steps >= 1,
                "{mat:?}: a carving material needs at least one DDA step"
            );
            assert!(
                depth.fade_distance_meters > 0.0,
                "{mat:?}: a carving material needs a finite fade distance"
            );
            // Against the cap the uniform resolve actually clamps to, in
            // whichever unit is selected — not a literal, which would silently
            // become the wrong unit's number the moment the switch moves.
            assert!(
                depth.depth_meters <= surface_depth_max_authored(),
                "{mat:?}: {} reaches past the relief ceiling ({} max, {})",
                depth.depth_meters,
                surface_depth_max_authored(),
                if surface_depth_is_texel_relative() {
                    "texels"
                } else {
                    "meters"
                },
            );
        }
    }

    #[test]
    fn flat_surface_depth_is_the_all_zero_default() {
        assert_eq!(SurfaceDepth::FLAT.depth_meters, 0.0);
        assert_eq!(SurfaceDepth::FLAT.quantize_levels, 0);
        assert_eq!(SurfaceDepth::FLAT.max_steps, 0);
        assert_eq!(SurfaceDepth::FLAT.fade_distance_meters, 0.0);
    }

    #[test]
    fn non_metal_materials_do_not_ricochet() {
        for mat in [
            Material::Concrete,
            Material::Grate,
            Material::Glass,
            Material::Wood,
            Material::Default,
        ] {
            assert!(!mat.properties().ricochet, "{:?} should not ricochet", mat);
        }
    }
}
