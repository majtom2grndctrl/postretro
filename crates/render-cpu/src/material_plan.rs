// Material uniform packing and submesh material draw planning.
// See: context/lib/rendering_pipeline.md §7.3, §9 · resource_management.md §4.6

use std::path::Path;

/// Highest valid LOD index for a chain of `mip_count` mips.
pub fn mip_lod_max_clamp(mip_count: u32) -> f32 {
    mip_count.saturating_sub(1) as f32
}

pub const MATERIAL_UNIFORM_SIZE: usize = 32;

/// Byte layout of the per-material uniform, mirrored EXACTLY by the
/// `MaterialUniform` struct in both `forward.wgsl` and `kinematic_brush.wgsl`
/// (`material_uniform_layout_is_mirrored_by_both_world_shaders` pins it):
///
/// ```text
///   0..4   shininess                       16..20  surface_depth_meters
///   4..8   emissive_strength               20..24  surface_depth_fade_distance
///   8..12  surface_depth_peak_raise        24..28  surface_depth_quantize_levels
///  12..16  surface_depth_trough            28..32  surface_depth_march (packed)
/// ```
///
/// Bytes 8..16 carry the material's relief band, QUANTIZED with its level
/// count — the peak raise as a fraction in `[0, 1]`, the trough in `[−1, 0]`.
/// The buffer has no padding. Surface Depth fits the 32 bytes every material
/// uploads, so it needs no buffer resize, no new binding, and no change to the
/// 128-byte group-0 `Uniforms` ABI.
///
/// Every byte from 8 on is zero for the flat material: depth 0, empty band, no
/// fade, no steps, has-depth clear.
pub fn build_material_uniform(
    shininess: f32,
    emissive_strength: f32,
    surface_depth: crate::surface_depth::SurfaceDepthUniform,
) -> [u8; MATERIAL_UNIFORM_SIZE] {
    let mut bytes = [0u8; MATERIAL_UNIFORM_SIZE];
    bytes[0..4].copy_from_slice(&shininess.to_le_bytes());
    bytes[4..8].copy_from_slice(&emissive_strength.to_le_bytes());
    bytes[8..12].copy_from_slice(&surface_depth.relief.peak_raise.to_le_bytes());
    bytes[12..16].copy_from_slice(&surface_depth.relief.trough.to_le_bytes());
    bytes[16..20].copy_from_slice(&surface_depth.depth.depth_meters.to_le_bytes());
    bytes[20..24].copy_from_slice(&surface_depth.depth.fade_distance_meters.to_le_bytes());
    bytes[24..28].copy_from_slice(&(surface_depth.depth.quantize_levels as f32).to_le_bytes());
    bytes[28..32].copy_from_slice(&surface_depth.march_word().to_le_bytes());
    bytes
}

/// Everything needed to rebuild ONE material's uniform bytes at any Surface
/// Depth setting, with no GPU access.
///
/// The renderer retains this beside each material's uniform buffer so the
/// player's Surface Depth switch can be applied live by rewriting the
/// buffer — `queue.write_buffer`, not a bind-group rebuild
/// (`resource_management.md` §8.2: handles are stable, nothing allocates during
/// gameplay) and not a new group-0 uniform field (that struct is exactly 128
/// bytes under a 4-way ABI contract).
///
/// The texture facts are recorded at bind-group build time from the slot that
/// ACTUALLY loaded, not from the material prefix, so a later rewrite cannot
/// resurrect a march for a material whose `.prm` has no height sibling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialUniformPlan {
    pub shininess: f32,
    pub emissive_strength: f32,
    /// Model-only flag in the first unused Surface Depth word. Always false
    /// on world materials, where the relief band owns this word.
    pub model_emissive_flicker: bool,
    /// The material prefix's own tuning, BEFORE the player's level is
    /// applied. Storing the authored value is what lets a rewrite turn the
    /// effect back on as well as off, and keeps range changes from compounding.
    pub surface_depth: postretro_render_data::material::SurfaceDepth,
    /// The bound specular slot is a surface map: two-channel `Rg8Unorm` or
    /// four-channel `Rgba8Unorm`, either carrying stored height in G.
    pub specular_is_surface_map: bool,
    /// Mip levels actually uploaded to that slot; clamps the DDA's base mip.
    pub specular_mip_count: u32,
    /// Residency's requested base mip, today always
    /// [`crate::surface_depth::SURFACE_DEPTH_RESIDENT_BASE_MIP`].
    pub requested_base_mip: u32,
    /// The slot's RAW relief band at every uploaded mip, measured at load by
    /// [`crate::surface_depth::surface_relief_from_surface_map`]. The uniform
    /// build picks the base mip's band and quantizes it, where the level count
    /// is.
    pub surface_relief: crate::surface_depth::SurfaceReliefLevels,
    /// The slots' holes, measured at load by
    /// [`crate::surface_depth::CutoutHoles::measure`]. Set only for a cutout:
    /// other textures keep low alpha that cuts nothing.
    pub cutout_holes: crate::surface_depth::CutoutHoles,
}

impl MaterialUniformPlan {
    /// Plan one material against the slot that actually loaded.
    /// `emissive_strength` is the texture's baked strength (PRL id 60), the one
    /// the bake's reflection capture shades with, or a model's glow strength.
    pub fn new(
        material: postretro_render_data::material::Material,
        emissive_strength: f32,
        specular_is_surface_map: bool,
        specular_mip_count: u32,
        surface_relief: crate::surface_depth::SurfaceReliefLevels,
    ) -> Self {
        Self {
            shininess: material.shininess(),
            emissive_strength,
            model_emissive_flicker: false,
            surface_depth: material.surface_depth(),
            specular_is_surface_map,
            specular_mip_count,
            requested_base_mip: crate::surface_depth::SURFACE_DEPTH_RESIDENT_BASE_MIP,
            surface_relief,
            cutout_holes: crate::surface_depth::CutoutHoles::NONE,
        }
    }

    /// The Surface Depth fields this material uploads at `tier`: what
    /// [`Self::uniform_bytes`] packs, for a caller that reports them.
    pub fn surface_depth_uniform(
        self,
        tier: impl Into<crate::surface_depth::SurfaceDepthTier>,
    ) -> crate::surface_depth::SurfaceDepthUniform {
        crate::surface_depth::SurfaceDepthUniform::resolve(
            self.surface_depth,
            tier,
            self.specular_is_surface_map,
            self.specular_mip_count,
            self.requested_base_mip,
            self.surface_relief,
        )
        .with_cutout(self.cutout_holes)
    }

    /// Whether the shader can march this material at any switch state: its
    /// uniform at `On` carries the has-depth bit and a positive depth
    /// ([`crate::surface_depth::surface_depth_has_map`]). `Off` packs the flat
    /// row, so a plan this is false for never marches, and a pipeline built
    /// without the march draws it exactly: the march's own first early-out
    /// returns the flat result.
    pub fn can_march(self) -> bool {
        let on = self.surface_depth_uniform(crate::surface_depth::SurfaceDepthQuality::On);
        crate::surface_depth::surface_depth_has_map(on.march_word(), on.depth.depth_meters)
    }

    /// The exact 32 bytes this material uploads at `tier`.
    ///
    /// Deterministic and total: the same plan and tier always produce the same
    /// bytes, so a live rewrite and a fresh level install agree byte for byte.
    pub fn uniform_bytes(
        self,
        tier: impl Into<crate::surface_depth::SurfaceDepthTier>,
    ) -> [u8; MATERIAL_UNIFORM_SIZE] {
        let mut bytes = build_material_uniform(
            self.shininess,
            self.emissive_strength,
            self.surface_depth_uniform(tier),
        );
        if self.model_emissive_flicker {
            debug_assert!(!self.specular_is_surface_map);
            bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        }
        bytes
    }
}

#[cfg(test)]
mod material_uniform_tests {
    use super::*;
    use crate::surface_depth::{
        SURFACE_DEPTH_HAS_DEPTH_BIT, SurfaceDepthQuality, SurfaceDepthTier, SurfaceDepthUniform,
        SurfaceRelief, SurfaceReliefLevels, surface_depth_distance_fade, surface_height_quantize,
    };
    use postretro_render_data::material::{Material, SurfaceDepth, TextureMaterial};

    fn f32_at(bytes: &[u8; MATERIAL_UNIFORM_SIZE], offset: usize) -> f32 {
        f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    /// A concrete-like band: stones rise, mortar sinks to full depth.
    const STONES: SurfaceReliefLevels = SurfaceReliefLevels::splat(SurfaceRelief {
        peak_raise: 0.6,
        trough: -1.0,
    });

    #[test]
    fn material_uniform_packs_shininess_and_emissive_strength_in_first_row() {
        let bytes = build_material_uniform(32.0, 4.0, SurfaceDepthUniform::FLAT);
        assert_eq!(bytes.len(), MATERIAL_UNIFORM_SIZE);
        assert_eq!(&bytes[0..4], &32.0f32.to_le_bytes());
        assert_eq!(&bytes[4..8], &4.0f32.to_le_bytes());
    }

    #[test]
    fn a_flat_material_leaves_everything_past_the_first_two_words_zero() {
        // The pre-Surface-Depth contents of this buffer, byte for byte: an
        // existing material must upload exactly what it used to.
        let bytes = build_material_uniform(32.0, 4.0, SurfaceDepthUniform::FLAT);
        assert!(bytes[8..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn material_uniform_packs_surface_depth_in_the_second_row() {
        let resolved = SurfaceDepthUniform::resolve(
            SurfaceDepth {
                depth_meters: 0.02,
                quantize_levels: 12,
                max_steps: 48,
                fade_distance_meters: 14.0,
            },
            SurfaceDepthQuality::On,
            true,
            11,
            crate::surface_depth::SURFACE_DEPTH_RESIDENT_BASE_MIP,
            STONES,
        );
        let bytes = build_material_uniform(4.0, 0.0, resolved);
        assert_eq!(&bytes[16..20], &0.02f32.to_le_bytes());
        assert_eq!(&bytes[20..24], &14.0f32.to_le_bytes());
        assert_eq!(&bytes[24..28], &12.0f32.to_le_bytes());
        let march = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
        assert_ne!(march & SURFACE_DEPTH_HAS_DEPTH_BIT, 0);
        assert_eq!(march & 0xFF, 48);
    }

    /// Bytes 8..12 are the QUANTIZED peak, 12..16 the quantized trough: the
    /// plan carries raw values and the build applies the material's levels.
    #[test]
    fn the_relief_band_rides_in_bytes_8_to_16_quantized_at_build() {
        let raw = SurfaceReliefLevels::splat(SurfaceRelief {
            peak_raise: 0.3,
            trough: -0.25,
        });
        let plan = MaterialUniformPlan::new(Material::Concrete, 0.0, true, 11, raw);
        assert_eq!(
            plan.surface_relief, raw,
            "the plan keeps the raw load values"
        );
        let bytes = plan.uniform_bytes(SurfaceDepthQuality::On);
        let levels = Material::Concrete.surface_depth().quantize_levels as f32;
        assert_eq!(f32_at(&bytes, 8), surface_height_quantize(0.3, levels));
        assert_eq!(f32_at(&bytes, 12), surface_height_quantize(-0.25, levels));
        // Concrete's 6 levels: 0.3 → 2/6, and −0.25 sits on a half step → −1/6.
        assert_eq!(f32_at(&bytes, 8), 2.0 / 6.0);
        assert_eq!(f32_at(&bytes, 12), -1.0 / 6.0);
    }

    /// A chain whose coarse mips overshoot mip 0 (a filter lobe), measured per
    /// level the way the load path does.
    fn overshooting_chain() -> SurfaceReliefLevels {
        SurfaceReliefLevels::from_bands(&[
            SurfaceRelief {
                peak_raise: 0.25,
                trough: -0.5,
            },
            SurfaceRelief {
                peak_raise: 0.75,
                trough: -1.0,
            },
            SurfaceRelief {
                peak_raise: 1.0,
                trough: -1.0,
            },
        ])
    }

    #[test]
    fn a_coarse_mip_overshoot_does_not_move_the_band_of_base_mip_zero() {
        let plan = MaterialUniformPlan::new(Material::Concrete, 0.0, true, 3, overshooting_chain());
        let bytes = plan.uniform_bytes(SurfaceDepthQuality::On);
        let levels = Material::Concrete.surface_depth().quantize_levels as f32;
        assert_eq!(f32_at(&bytes, 8), surface_height_quantize(0.25, levels));
        assert_eq!(f32_at(&bytes, 12), surface_height_quantize(-0.5, levels));
        let march = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
        assert_eq!((march >> 8) & 0xF, 0, "the march reads base mip 0");
    }

    #[test]
    fn another_base_mip_packs_its_own_band() {
        let mut plan =
            MaterialUniformPlan::new(Material::Concrete, 0.0, true, 3, overshooting_chain());
        plan.requested_base_mip = 1;
        let bytes = plan.uniform_bytes(SurfaceDepthQuality::On);
        let levels = Material::Concrete.surface_depth().quantize_levels as f32;
        assert_eq!(f32_at(&bytes, 8), surface_height_quantize(0.75, levels));
        assert_eq!(f32_at(&bytes, 12), surface_height_quantize(-1.0, levels));
        // A request past the uploaded chain clamps to the last level's band.
        plan.requested_base_mip = 9;
        let bytes = plan.uniform_bytes(SurfaceDepthQuality::On);
        assert_eq!(f32_at(&bytes, 8), surface_height_quantize(1.0, levels));
    }

    #[test]
    fn off_then_on_round_trips_byte_for_byte() {
        let plan = MaterialUniformPlan::new(Material::Concrete, 0.0, true, 3, overshooting_chain());
        let on = plan.uniform_bytes(SurfaceDepthQuality::On);
        let _ = plan.uniform_bytes(SurfaceDepthQuality::Off);
        assert_eq!(plan.uniform_bytes(SurfaceDepthQuality::On), on);
    }

    // -- Off and On: the bytes a live rewrite uploads --

    /// A carving material with a real surface map: the plan the renderer keeps
    /// for a `.prm` whose specular slot baked to `Rg8Unorm`.
    fn carving_plan() -> MaterialUniformPlan {
        MaterialUniformPlan::new(Material::Concrete, 4.0, true, 11, STONES)
    }

    #[test]
    fn off_uploads_bytes_identical_to_a_material_with_no_surface_map() {
        let plan = carving_plan();
        let flat_material_bytes = build_material_uniform(
            Material::Concrete.shininess(),
            4.0,
            SurfaceDepthUniform::FLAT,
        );
        assert_eq!(
            plan.uniform_bytes(SurfaceDepthQuality::Off),
            flat_material_bytes,
            "Off must be bit-identical to the flat path",
        );
        assert!(
            plan.uniform_bytes(SurfaceDepthQuality::Off)[8..]
                .iter()
                .all(|&byte| byte == 0),
            "Off must upload the historical all-zero surface-depth bytes",
        );
    }

    #[test]
    fn an_all_mid_gray_map_uploads_bytes_identical_to_no_map() {
        // An empty band marches nothing, so it costs what no map costs.
        let mid_gray =
            MaterialUniformPlan::new(Material::Concrete, 0.0, true, 11, SurfaceReliefLevels::FLAT);
        let no_map =
            MaterialUniformPlan::new(Material::Concrete, 0.0, false, 1, SurfaceReliefLevels::FLAT);
        assert_eq!(
            mid_gray.uniform_bytes(SurfaceDepthQuality::On),
            no_map.uniform_bytes(SurfaceDepthQuality::On),
        );
    }

    #[test]
    fn neither_state_alters_shininess_or_emissive_strength() {
        let plan = carving_plan();
        let on = plan.uniform_bytes(SurfaceDepthQuality::On);
        for quality in SurfaceDepthQuality::ALL {
            assert_eq!(
                plan.uniform_bytes(quality)[..8],
                on[..8],
                "{quality:?} must not disturb shininess/emissive_strength",
            );
        }
    }

    #[test]
    fn the_two_states_upload_distinct_surface_depth_bytes() {
        let plan = carving_plan();
        let off = plan.uniform_bytes(SurfaceDepthQuality::Off);
        let on = plan.uniform_bytes(SurfaceDepthQuality::On);
        assert_ne!(
            off[8..],
            on[8..],
            "the switch must change what the GPU reads"
        );

        // `On` is the material's own tuning, verbatim, with the full budget.
        let authored = Material::Concrete.surface_depth();
        assert_eq!(on[16..20], authored.depth_meters.to_le_bytes());
        assert_eq!(on[20..24], authored.fade_distance_meters.to_le_bytes());
        assert_eq!(on[24..28], (authored.quantize_levels as f32).to_le_bytes());

        let on_march = crate::surface_depth::unpack_surface_depth_march(u32::from_le_bytes(
            on[28..32].try_into().unwrap(),
        ));
        assert!(on_march.has_depth);
        assert_eq!(on_march.max_steps, authored.max_steps);
        assert!(on_march.shadow_light_budget > 0);

        // `Off` is every surface-depth byte zeroed, band and budget included.
        assert!(off[8..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn a_material_with_no_surface_map_is_switch_independent() {
        // The whole point of deciding has-depth from the LOADED slot: neither
        // state may make a material without an `_h.png` sibling march, even
        // with a band that says it has relief.
        let plan = MaterialUniformPlan::new(Material::Concrete, 0.0, false, 11, STONES);
        for quality in SurfaceDepthQuality::ALL {
            assert!(
                plan.uniform_bytes(quality)[8..].iter().all(|&b| b == 0),
                "{quality:?} must leave a map-less material on the flat path",
            );
        }
    }

    /// A plan that cannot march leaves the march off at every switch state,
    /// so a march-free pipeline draws it exactly; one that can marches at On.
    #[test]
    fn a_plan_marches_at_some_state_only_where_it_can_march() {
        let mid_gray =
            MaterialUniformPlan::new(Material::Concrete, 0.0, true, 11, SurfaceReliefLevels::FLAT);
        let no_map = MaterialUniformPlan::new(Material::Concrete, 0.0, false, 11, STONES);
        let flat_prefix = MaterialUniformPlan::new(Material::Glass, 0.0, true, 4, STONES);
        for (plan, can) in [
            (carving_plan(), true),
            (mid_gray, false),
            (no_map, false),
            (flat_prefix, false),
        ] {
            assert_eq!(plan.can_march(), can, "{plan:?}");
            for quality in SurfaceDepthQuality::ALL {
                let packed = plan.surface_depth_uniform(quality);
                let marches = crate::surface_depth::surface_depth_has_map(
                    packed.march_word(),
                    packed.depth.depth_meters,
                );
                assert_eq!(
                    marches,
                    can && quality == SurfaceDepthQuality::On,
                    "{plan:?} at {quality:?}"
                );
            }
        }
    }

    #[test]
    fn a_switch_change_is_reversible_byte_for_byte() {
        let plan = carving_plan();
        let on = plan.uniform_bytes(SurfaceDepthQuality::On);
        let _ = plan.uniform_bytes(SurfaceDepthQuality::Off);
        assert_eq!(plan.uniform_bytes(SurfaceDepthQuality::On), on);
    }

    // -- The player levels' range: the bytes a live rewrite uploads --

    fn at_range(quality: SurfaceDepthQuality, range: f32) -> SurfaceDepthTier {
        SurfaceDepthTier { quality, range }
    }

    #[test]
    fn a_range_of_one_uploads_the_authored_bytes() {
        let bytes = carving_plan().uniform_bytes(at_range(SurfaceDepthQuality::On, 1.0));
        assert_eq!(bytes, carving_plan().uniform_bytes(SurfaceDepthQuality::On));
        let authored = Material::Concrete.surface_depth();
        assert_eq!(bytes[20..24], authored.fade_distance_meters.to_le_bytes());
    }

    #[test]
    fn range_moves_only_the_fade_distance() {
        let plan = carving_plan();
        let authored = plan.uniform_bytes(SurfaceDepthQuality::On);
        let fade = Material::Concrete.surface_depth().fade_distance_meters;
        for range in [0.25, 2.0, 4.0] {
            let bytes = plan.uniform_bytes(at_range(SurfaceDepthQuality::On, range));
            assert_eq!(f32_at(&bytes, 20), fade * range, "range {range}");
            assert_eq!(bytes[..20], authored[..20], "range {range}");
            assert_eq!(bytes[24..], authored[24..], "range {range}");
        }
    }

    // Every level leaves a cutout whole at any distance a view reaches, and the
    // fade stays a number: the shader divides by a fraction of the uploaded
    // distance.
    #[test]
    fn no_range_brings_a_cutout_texture_into_its_distance_fade() {
        let plan = MaterialUniformPlan {
            surface_depth: TextureMaterial {
                material: Material::Grate,
                cutout: true,
                ..TextureMaterial::DEFAULT
            }
            .surface_depth(),
            ..MaterialUniformPlan::new(Material::Grate, 0.0, true, 11, STONES)
        };
        for range in [0.25, 1.0, 10.0] {
            let bytes = plan.uniform_bytes(at_range(SurfaceDepthQuality::On, range));
            for distance in [0.0, 100.0, 10_000.0] {
                assert_eq!(
                    surface_depth_distance_fade(distance, f32_at(&bytes, 20)),
                    1.0,
                    "range {range}, {distance} m"
                );
            }
        }
    }

    /// A plan's holes are in its word, and in nothing else: not at Off, and not
    /// in whether it marches, which picks its pipeline.
    #[test]
    fn cutout_holes_reach_the_word_at_on_alone() {
        use crate::surface_depth::{CutoutHoles, unpack_surface_depth_march};
        let open = MaterialUniformPlan::new(Material::Grate, 0.0, true, 11, STONES);
        let plan = MaterialUniformPlan {
            cutout_holes: CutoutHoles {
                extent: [5, 5],
                bar_floor: 1.0 / 3.0,
                hole_floor: -1.0,
                coverage: 0.6,
            },
            ..open
        };
        assert!(plan.can_march() && open.can_march());
        let on = plan.uniform_bytes(SurfaceDepthQuality::On);
        let word = u32::from_le_bytes(on[28..32].try_into().unwrap());
        assert_eq!(
            unpack_surface_depth_march(word).cutout.reach_half_texels,
            [8, 8]
        );
        // The word is all the holes reach.
        assert_eq!(on[..28], open.uniform_bytes(SurfaceDepthQuality::On)[..28]);
        assert_eq!(
            plan.uniform_bytes(SurfaceDepthQuality::Off),
            open.uniform_bytes(SurfaceDepthQuality::Off)
        );
        // No surface map: no wall to close a hole with.
        let unmapped = MaterialUniformPlan {
            specular_is_surface_map: false,
            ..plan
        };
        assert!(!unmapped.can_march());
        assert_eq!(
            unmapped
                .surface_depth_uniform(SurfaceDepthQuality::On)
                .march_word(),
            0
        );
    }

    #[test]
    fn off_ignores_the_range() {
        let plan = carving_plan();
        let off = plan.uniform_bytes(SurfaceDepthQuality::Off);
        for range in [0.25, 4.0] {
            assert_eq!(
                plan.uniform_bytes(at_range(SurfaceDepthQuality::Off, range)),
                off,
                "range {range}"
            );
        }
    }

    /// The renderer's load log reports `surface_depth_uniform`, so it must be
    /// exactly what the bytes pack — including FLAT for a flat prefix whose
    /// slot still carries a surface map.
    #[test]
    fn the_reported_surface_depth_is_what_the_bytes_pack() {
        for material in [Material::Concrete, Material::Glass] {
            let plan = MaterialUniformPlan::new(material, 0.0, true, 4, STONES);
            for quality in SurfaceDepthQuality::ALL {
                let packed = plan.surface_depth_uniform(quality);
                assert_eq!(
                    plan.uniform_bytes(quality),
                    build_material_uniform(plan.shininess, plan.emissive_strength, packed),
                );
            }
        }
        let glass = MaterialUniformPlan::new(Material::Glass, 0.0, true, 4, STONES);
        assert_eq!(
            glass.surface_depth_uniform(SurfaceDepthQuality::On),
            crate::surface_depth::SurfaceDepthUniform::FLAT,
        );
    }

    /// Shininess and Surface Depth come from the prefix; emissive strength is
    /// the baked value the caller passes, whatever the prefix.
    #[test]
    fn the_plan_records_prefix_shininess_and_the_baked_emissive_strength() {
        for strength in [0.0, 1.0, 4.0] {
            let plan = MaterialUniformPlan::new(Material::Metal, strength, true, 4, STONES);
            let bytes = plan.uniform_bytes(SurfaceDepthQuality::On);
            assert_eq!(&bytes[0..4], &Material::Metal.shininess().to_le_bytes());
            assert_eq!(&bytes[4..8], &strength.to_le_bytes());
            assert_eq!(plan.surface_depth, Material::Metal.surface_depth());
        }
    }

    #[test]
    fn the_plan_clamps_the_base_mip_to_the_uploaded_chain() {
        // A one-level chain (the placeholder shape) can only ever load level 0.
        let plan = MaterialUniformPlan {
            requested_base_mip: 9,
            ..MaterialUniformPlan::new(Material::Concrete, 0.0, true, 1, STONES)
        };
        let march = crate::surface_depth::unpack_surface_depth_march(u32::from_le_bytes(
            plan.uniform_bytes(SurfaceDepthQuality::On)[28..32]
                .try_into()
                .unwrap(),
        ));
        assert_eq!(march.base_mip, 0);
    }
}

/// Every skinned model material's uniform plan: `Material::Default`'s
/// shininess (the fallback exponent where a texel has no `_p` smoothness),
/// the submesh's baked glow strength, and no surface map. Models never march,
/// so the bytes pack flat in every Surface Depth state.
pub fn model_material_uniform_plan(emissive_strength: f32) -> MaterialUniformPlan {
    MaterialUniformPlan::new(
        postretro_render_data::material::Material::Default,
        emissive_strength,
        false,
        1,
        crate::surface_depth::SurfaceReliefLevels::FLAT,
    )
}

/// Whether the Surface Depth tier changes any byte a model material uploads.
/// Derived from the model uniform plan itself, so a plan that starts reading
/// a surface map flips it, and the model cache key starts carrying the tier.
/// Off against on answers for the range too: only a plan that marches at On
/// uploads a fade distance.
pub fn model_materials_shape_surface_depth() -> bool {
    let plan = model_material_uniform_plan(1.0);
    let off = plan.uniform_bytes(crate::surface_depth::SurfaceDepthQuality::Off);
    crate::surface_depth::SurfaceDepthQuality::ALL
        .iter()
        .any(|&quality| plan.uniform_bytes(quality) != off)
}

/// One submesh draw: its index range and the material (bind group) it binds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmeshDraw {
    pub material: usize,
    pub indices: std::ops::Range<u32>,
}

/// One distinct model material: the texture bundle it binds (an index into
/// [`SubmeshMaterialPlan::distinct_keys`]) and its glow settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubmeshMaterial {
    pub texture: usize,
    pub emissive_strength: f32,
    pub emissive_flicker: bool,
}

impl SubmeshMaterial {
    pub fn uniform_plan(self) -> MaterialUniformPlan {
        MaterialUniformPlan {
            model_emissive_flicker: self.emissive_flicker,
            ..model_material_uniform_plan(self.emissive_strength)
        }
    }
}

/// One texture upload per bundle, one bind group per combination of
/// bundle, strength and flicker. Submeshes can share an atlas without
/// sharing glow settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SubmeshMaterialPlan {
    pub distinct_keys: Vec<String>,
    pub materials: Vec<SubmeshMaterial>,
    pub draws: Vec<SubmeshDraw>,
}

pub fn plan_submesh_materials(
    submeshes: &[postretro_model::gltf_loader::Submesh],
) -> SubmeshMaterialPlan {
    let mut distinct_keys: Vec<String> = Vec::new();
    let mut materials: Vec<SubmeshMaterial> = Vec::new();
    let mut draws: Vec<SubmeshDraw> = Vec::with_capacity(submeshes.len());
    for sub in submeshes {
        let texture = match distinct_keys.iter().position(|k| k == &sub.material_key) {
            Some(idx) => idx,
            None => {
                distinct_keys.push(sub.material_key.clone());
                distinct_keys.len() - 1
            }
        };
        // Two strengths that upload different bytes are different materials.
        let strength_bits = sub.emissive_strength.to_bits();
        let material = match materials.iter().position(|m| {
            m.texture == texture
                && m.emissive_strength.to_bits() == strength_bits
                && m.emissive_flicker == sub.emissive_flicker
        }) {
            Some(idx) => idx,
            None => {
                materials.push(SubmeshMaterial {
                    texture,
                    emissive_strength: sub.emissive_strength,
                    emissive_flicker: sub.emissive_flicker,
                });
                materials.len() - 1
            }
        };
        draws.push(SubmeshDraw {
            material,
            indices: sub.indices.clone(),
        });
    }
    SubmeshMaterialPlan {
        distinct_keys,
        materials,
        draws,
    }
}

pub fn parse_blake3_key(hex: &str) -> [u8; 32] {
    let mut key = [0u8; 32];
    if hex.len() != 64 {
        return [0u8; 32];
    }

    for (byte, pair) in key.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0.iter()) {
        let [high, low] = pair;
        let (Some(high), Some(low)) = (ascii_hex_nibble(*high), ascii_hex_nibble(*low)) else {
            return [0u8; 32];
        };
        *byte = (high << 4) | low;
    }
    key
}

fn ascii_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn resolve_model_open_path_and_handle(
    model_rel: &str,
    content_root: &Path,
) -> (std::path::PathBuf, postretro_model::ModelHandle) {
    (
        content_root.join(model_rel),
        postretro_model::ModelHandle::from(model_rel.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_model::gltf_loader::Submesh;

    fn submesh(key: &str, start: u32, end: u32) -> Submesh {
        glowing(key, 0.0, start, end)
    }

    fn glowing(key: &str, emissive_strength: f32, start: u32, end: u32) -> Submesh {
        Submesh {
            material_key: key.to_string(),
            emissive_strength,
            emissive_flicker: false,
            indices: start..end,
        }
    }

    #[test]
    fn a_flickering_material_shares_the_texture_but_not_the_static_uniform() {
        use crate::surface_depth::SurfaceDepthQuality;
        let steady = glowing("atlas", 8.0, 0, 3);
        let mut flame = glowing("atlas", 8.0, 3, 6);
        flame.emissive_flicker = true;
        let plan = plan_submesh_materials(&[steady, flame]);
        assert_eq!(plan.distinct_keys.len(), 1);
        assert_eq!(plan.materials.len(), 2);
        for quality in SurfaceDepthQuality::ALL {
            let bytes = |i: usize| plan.materials[i].uniform_plan().uniform_bytes(quality);
            assert_eq!(&bytes(0)[8..12], &0u32.to_le_bytes());
            assert_eq!(&bytes(1)[8..12], &1u32.to_le_bytes());
        }
    }

    #[test]
    fn a_shared_bundle_at_two_strengths_is_two_materials_over_one_texture() {
        let gun = "a".repeat(64);
        let trim = "b".repeat(64);
        let submeshes = vec![
            glowing(&gun, 0.0, 0, 3),
            glowing(&gun, 4.0, 3, 6),
            glowing(&trim, 4.0, 6, 9),
            glowing(&gun, 4.0, 9, 12),
            glowing(&gun, 0.0, 12, 15),
        ];
        let plan = plan_submesh_materials(&submeshes);
        assert_eq!(plan.distinct_keys, vec![gun, trim]);
        assert_eq!(
            plan.materials,
            vec![
                SubmeshMaterial {
                    texture: 0,
                    emissive_strength: 0.0,
                    emissive_flicker: false,
                },
                SubmeshMaterial {
                    texture: 0,
                    emissive_strength: 4.0,
                    emissive_flicker: false,
                },
                SubmeshMaterial {
                    texture: 1,
                    emissive_strength: 4.0,
                    emissive_flicker: false,
                },
            ]
        );
        assert_eq!(
            plan.draws.iter().map(|d| d.material).collect::<Vec<_>>(),
            vec![0, 1, 2, 1, 0],
        );
    }

    // The model uniform: Default's shininess as the fallback exponent, the
    // submesh's strength, and flat Surface Depth bytes at every tier.
    #[test]
    fn a_model_uniform_packs_default_shininess_its_strength_and_no_surface_depth() {
        use crate::surface_depth::SurfaceDepthQuality;
        use postretro_render_data::material::Material;
        for strength in [0.0f32, 2.5] {
            let plan = model_material_uniform_plan(strength);
            for quality in SurfaceDepthQuality::ALL {
                let bytes = plan.uniform_bytes(quality);
                assert_eq!(bytes[0..4], Material::Default.shininess().to_le_bytes());
                assert_eq!(bytes[4..8], strength.to_le_bytes());
                assert!(bytes[8..].iter().all(|&byte| byte == 0), "{quality:?}");
            }
            assert!(!plan.can_march());
        }
        assert!(!model_materials_shape_surface_depth());
    }

    #[test]
    fn parse_blake3_key_parses_valid_hex_to_expected_bytes() {
        let hex = (0u8..32).map(|b| format!("{b:02x}")).collect::<String>();
        let result = parse_blake3_key(&hex);
        let expected: [u8; 32] = std::array::from_fn(|i| i as u8);
        assert_eq!(result, expected);
    }

    #[test]
    fn parse_blake3_key_wrong_length_returns_zero_sentinel() {
        assert_eq!(parse_blake3_key(&"a".repeat(63)), [0u8; 32]);
    }

    #[test]
    fn parse_blake3_key_non_hex_chars_return_zero_sentinel() {
        let bad = format!("zz{}", "00".repeat(31));
        assert_eq!(parse_blake3_key(&bad), [0u8; 32]);
    }

    #[test]
    fn parse_blake3_key_non_ascii_input_does_not_panic_and_returns_zero_sentinel() {
        let non_ascii = "é".repeat(32);
        assert_eq!(non_ascii.len(), 64);
        let result = std::panic::catch_unwind(|| parse_blake3_key(&non_ascii));
        assert!(result.is_ok());
        assert_eq!(result.expect("parser must not panic"), [0u8; 32]);
    }

    #[test]
    fn parse_blake3_key_maps_zero_sentinel_to_zero_key() {
        assert_eq!(parse_blake3_key(&"0".repeat(64)), [0u8; 32]);
    }

    #[test]
    fn model_cache_key_is_the_verbatim_handle_while_open_path_is_joined() {
        let content_root = Path::new("/content/root");
        let model_rel = "models/x/scene.gltf";
        let (open_path, handle) = resolve_model_open_path_and_handle(model_rel, content_root);
        assert_eq!(open_path, content_root.join(model_rel));
        assert_eq!(handle, postretro_model::ModelHandle::from(model_rel));
        assert_ne!(handle.as_str(), open_path.to_string_lossy());
    }

    #[test]
    fn plan_records_one_draw_per_submesh_covering_every_range() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let c = "c".repeat(64);
        let submeshes = vec![submesh(&a, 0, 6), submesh(&b, 6, 12), submesh(&c, 12, 15)];

        let plan = plan_submesh_materials(&submeshes);

        assert_eq!(plan.distinct_keys, vec![a, b, c]);
        assert_eq!(plan.draws.len(), 3);
        assert_eq!(plan.draws[0].indices, 0..6);
        assert_eq!(plan.draws[1].indices, 6..12);
        assert_eq!(plan.draws[2].indices, 12..15);
        assert_eq!(
            plan.draws.iter().map(|d| d.material).collect::<Vec<_>>(),
            vec![0, 1, 2],
        );
    }

    #[test]
    fn plan_dedups_repeated_material_key_to_one_build() {
        let shared = "f".repeat(64);
        let submeshes = vec![
            submesh(&shared, 0, 3),
            submesh(&shared, 3, 6),
            submesh(&shared, 6, 9),
        ];

        let plan = plan_submesh_materials(&submeshes);

        assert_eq!(plan.distinct_keys, vec![shared]);
        assert_eq!(plan.draws.len(), 3);
        assert!(plan.draws.iter().all(|d| d.material == 0));
    }

    #[test]
    fn plan_mixes_shared_and_distinct_keys_with_first_seen_order() {
        let x = "1".repeat(64);
        let y = "2".repeat(64);
        let z = "3".repeat(64);
        let submeshes = vec![
            submesh(&x, 0, 3),
            submesh(&y, 3, 6),
            submesh(&x, 6, 9),
            submesh(&z, 9, 12),
        ];

        let plan = plan_submesh_materials(&submeshes);

        assert_eq!(plan.distinct_keys, vec![x, y, z]);
        assert_eq!(
            plan.draws.iter().map(|d| d.material).collect::<Vec<_>>(),
            vec![0, 1, 0, 2],
        );
        assert_eq!(plan.draws.len(), 4);
    }

    #[test]
    fn mip_lod_max_clamp_derivation() {
        assert_eq!(mip_lod_max_clamp(1), 0.0);
        assert_eq!(mip_lod_max_clamp(8), 7.0);
        assert_eq!(mip_lod_max_clamp(0), 0.0);
    }
}
