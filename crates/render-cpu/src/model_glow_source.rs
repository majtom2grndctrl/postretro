// What the photosensitivity limiter judges a model's glow by, taken from its
// materials as they are prepared for upload.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use postretro_level_format::glow_texels::{build_srgb_to_linear_lut, mean_glow_color};
use postretro_level_format::prm::{PrmFormat, PrmSlot};

use crate::emissive_flash::EmissiveFlashSource;
use crate::loaded_texture::slot_levels;
use crate::material_plan::SubmeshMaterialPlan;
use crate::texture_prep::PreparedTexture;

/// The `_e` slot's index in a bundle.
const EMISSIVE_SLOT: usize = 3;

/// The brightest of a model's materials: its glow strength × the luminance of
/// its texture's mean glow colour. `textures` is parallel to the plan's
/// distinct keys. Dark where no material glows, or where the glowing one's
/// `_e` slot never loaded and so binds the black placeholder.
pub fn model_glow_source(
    plan: &SubmeshMaterialPlan,
    textures: &[PreparedTexture],
) -> EmissiveFlashSource {
    let mut lut = None;
    let sources = textures.iter().enumerate().map(|(texture, prepared)| {
        let strength = plan
            .materials
            .iter()
            .filter(|material| material.texture == texture)
            .map(|material| material.emissive_strength)
            .fold(0.0, f32::max);
        // Only a glowing material's texels are worth walking.
        let PreparedTexture::Bundle { slots, .. } = prepared else {
            return EmissiveFlashSource::DARK;
        };
        match &slots[EMISSIVE_SLOT] {
            Ok(slot) if strength > 0.0 => {
                let lut = lut.get_or_insert_with(build_srgb_to_linear_lut);
                EmissiveFlashSource::new(strength, slot_mean(slot, lut))
            }
            _ => EmissiveFlashSource::DARK,
        }
    });
    EmissiveFlashSource::brightest_of(sources)
}

/// The slot's mean glow colour at full resolution. A slot in a format no baker
/// writes is judged as white, the brightest it could show, so the limiter
/// fails safe.
fn slot_mean(slot: &PrmSlot, lut: &[f32; 256]) -> [f32; 3] {
    match slot_levels(slot).first() {
        Some(&(_, _, mip0)) if slot.format == PrmFormat::Rgba8UnormSrgb => {
            mean_glow_color(mip0, lut)
        }
        _ => [1.0; 3],
    }
}

#[cfg(test)]
#[path = "model_glow_source_tests.rs"]
mod tests;
