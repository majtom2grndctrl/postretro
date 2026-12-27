// The per-bundle body world and model bakes share: dimension bails and slot encode.
// See: context/lib/build_pipeline.md §Baked texture mips

use super::specular_slot::{
    SourcePng, SpecularSources, bake_specular_slot, require_matching_slot_dimensions,
};
use super::*;

/// Every present input of one bundle, with the file it came from, and the
/// class it bakes as.
#[derive(Clone, Copy, Default)]
pub(super) struct BundleInputs<'a> {
    pub diffuse: Option<SourcePng<'a>>,
    pub specular: Option<SourcePng<'a>>,
    pub normal: Option<SourcePng<'a>>,
    pub emissive: Option<SourcePng<'a>>,
    pub height: Option<SourcePng<'a>>,
    pub smoothness: Option<SourcePng<'a>>,
    pub tint: Option<SourcePng<'a>>,
    pub class: SurfaceClass,
}

impl<'a> BundleInputs<'a> {
    pub fn sources(&self) -> BundleSources<'a> {
        let bytes = |png: Option<SourcePng<'a>>| png.map(|png| png.bytes);
        BundleSources {
            diffuse: bytes(self.diffuse),
            specular: bytes(self.specular),
            normal: bytes(self.normal),
            emissive: bytes(self.emissive),
            height: bytes(self.height),
            smoothness: bytes(self.smoothness),
            tint: bytes(self.tint),
            class: self.class,
        }
    }

    fn specular_sources(&self) -> SpecularSources<'a> {
        SpecularSources {
            specular: self.specular,
            height: self.height,
            smoothness: self.smoothness,
            tint: self.tint,
        }
    }
}

/// Bail unless the inputs that share the diffuse's lattice match it: `_e`,
/// and every sibling the specular slot interleaves. `name` names the bundle in
/// the message.
pub(super) fn require_bundle_dimensions(
    name: &str,
    inputs: &BundleInputs<'_>,
) -> anyhow::Result<()> {
    if let (Some(diffuse), Some(emissive)) = (inputs.diffuse, inputs.emissive) {
        let (diffuse_width, diffuse_height) = png_dimensions(diffuse.bytes, diffuse.path)?;
        let (emissive_width, emissive_height) = png_dimensions(emissive.bytes, emissive.path)?;
        if (emissive_width, emissive_height) != (diffuse_width, diffuse_height) {
            anyhow::bail!(
                "emissive texture {} is {emissive_width}x{emissive_height}, but diffuse texture {} for '{name}' is {diffuse_width}x{diffuse_height}; _e.png dimensions must match diffuse",
                emissive.path.display(),
                diffuse.path.display(),
            );
        }
    }
    // `_h`, `_p` and `_t` share the specular slot with `_s`, and the shader
    // reads them on the diffuse's lattice, so their dimensions are hard bails,
    // the way `_e` already is.
    require_matching_slot_dimensions(name, inputs.diffuse, &inputs.specular_sources())
}

/// Encode every present slot of a bundle whose dimensions
/// [`require_bundle_dimensions`] accepted. The header carries `bundle_hash`.
pub(super) fn encode_bundle(
    name: &str,
    inputs: &BundleInputs<'_>,
    bundle_hash: [u8; 32],
    lut: &[f32; 256],
) -> anyhow::Result<PrmFile> {
    let mut slots: [Option<PrmSlot>; 4] = [None, None, None, None];
    let mut slot_mask = PrmSlots::empty();

    if let Some(diffuse) = inputs.diffuse {
        slots[0] = Some(srgb_colour_slot(diffuse, inputs.class, lut)?);
        slot_mask |= PrmSlots::DIFFUSE;
    }
    // Slot 1 is the specular slot in whichever of its three forms the
    // siblings call for; any of `_s`, `_h`, `_p` or `_t` bakes it.
    if let Some(mut slot) = bake_specular_slot(&inputs.specular_sources())? {
        // The dimension bail holds a height map to the diffuse's lattice.
        if let (SurfaceClass::Cutout, Some(_), Some(diffuse)) =
            (inputs.class, inputs.height, &slots[0])
        {
            see_through::sink_height_under_holes(&mut slot, diffuse);
        }
        slots[1] = Some(slot);
        slot_mask |= PrmSlots::SPECULAR;
    }
    if let Some(normal) = inputs.normal {
        let (rgba, w, h) = decode_png_rgba(normal.bytes, normal.path)?;
        // BC5 needs both dims ≥ 4. A normal map smaller than 4×4 has no
        // valid BC5 level, so emitting the slot would write level_count = 0
        // with an empty payload — which the runtime cannot upload. Drop the
        // slot instead; the runtime substitutes its neutral-normal
        // placeholder for an absent NORMAL slot.
        let level_count = bc5_level_count(w as u16, h as u16);
        if level_count == 0 {
            log::warn!(
                "[prl-build] normal map for '{name}' is {w}x{h}, below the BC5 4x4 minimum — \
                 dropping the normal slot; the runtime neutral-normal placeholder will be used"
            );
        } else {
            slots[2] = Some(PrmSlot {
                format: PrmFormat::Bc5RgUnorm,
                width: w as u16,
                height: h as u16,
                level_count,
                payload: build_normal_bc5_chain(&rgba, w, h),
            });
            slot_mask |= PrmSlots::NORMAL;
        }
    }
    if let Some(emissive) = inputs.emissive {
        // The emissive map's alpha means nothing, whatever the class.
        slots[3] = Some(srgb_colour_slot(emissive, SurfaceClass::Opaque, lut)?);
        slot_mask |= PrmSlots::EMISSIVE;
    }

    Ok(PrmFile {
        header: PrmHeader {
            stage_version: STAGE_VERSION,
            slot_mask,
            bundle_hash,
            total_body_bytes: 0, // recomputed by to_bytes
            layer_count: 1,
        },
        slots,
    })
}

/// A diffuse or emissive slot: sRGB decode, linear filter, sRGB encode. A
/// see-through `class` weights the colour by alpha.
fn srgb_colour_slot(
    png: SourcePng<'_>,
    class: SurfaceClass,
    lut: &[f32; 256],
) -> anyhow::Result<PrmSlot> {
    let (rgba, w, h) = decode_png_rgba(png.bytes, png.path)?;
    let payload = match class {
        SurfaceClass::Opaque | SurfaceClass::Sky => build_diffuse_chain(&rgba, w, h, lut),
        SurfaceClass::Cutout => see_through::build_cutout_chain(&rgba, w, h, lut),
        SurfaceClass::Translucent => see_through::build_translucent_chain(&rgba, w, h, lut),
    };
    Ok(PrmSlot {
        format: PrmFormat::Rgba8UnormSrgb,
        width: w as u16,
        height: h as u16,
        level_count: expected_level_count(w as u16, h as u16),
        payload,
    })
}
