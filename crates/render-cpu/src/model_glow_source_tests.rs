// What a model's glow is judged by: its brightest material, taken from the
// prepared `_e` slots.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use super::*;
use crate::loaded_texture::{TextureSlotPolicy, texture_slot_plan};
use crate::material_plan::SubmeshMaterial;
use postretro_level_format::prm::PrmReadError;

/// A bundle whose `_e` mip 0 is `texels`, 2×1, over a white coarser mip.
fn bundle(texels: [[u8; 4]; 2]) -> PreparedTexture {
    slotted(Ok(PrmSlot {
        format: PrmFormat::Rgba8UnormSrgb,
        width: 2,
        height: 1,
        level_count: 2,
        payload: [texels[0], texels[1], [255; 4]].concat(),
    }))
}

fn slotted(emissive: Result<PrmSlot, PrmReadError>) -> PreparedTexture {
    let slots = [
        Err(PrmReadError::NotPresent),
        Err(PrmReadError::NotPresent),
        Err(PrmReadError::NotPresent),
        emissive,
    ];
    PreparedTexture::Bundle {
        name: "glow".into(),
        plan: texture_slot_plan(&slots, TextureSlotPolicy::ModelBundle),
        slots,
    }
}

fn plan(materials: &[(usize, f32)]) -> SubmeshMaterialPlan {
    SubmeshMaterialPlan {
        distinct_keys: Vec::new(),
        materials: materials
            .iter()
            .map(|&(texture, emissive_strength)| SubmeshMaterial {
                texture,
                emissive_strength,
            })
            .collect(),
        draws: Vec::new(),
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

// The mean leaves out black texels and coarser mips.
#[test]
fn a_model_is_judged_by_its_brightest_material() {
    let textures = [bundle([RED, BLACK]), bundle([GREEN, BLACK])];
    // Red shows 0.2126 a unit and green 0.7152.
    assert_eq!(
        model_glow_source(&plan(&[(0, 3.0), (1, 1.0)]), &textures),
        EmissiveFlashSource::new(1.0, [0.0, 1.0, 0.0])
    );
    assert_eq!(
        model_glow_source(&plan(&[(0, 4.0), (1, 1.0)]), &textures),
        EmissiveFlashSource::new(4.0, [1.0, 0.0, 0.0])
    );
    // One texture under two materials is judged at the stronger.
    assert_eq!(
        model_glow_source(&plan(&[(0, 1.0), (0, 5.0)]), &textures[..1]),
        EmissiveFlashSource::new(5.0, [1.0, 0.0, 0.0])
    );
}

#[test]
fn a_model_with_nothing_to_glow_is_dark() {
    let dark = [
        (plan(&[(0, 0.0)]), bundle([RED, RED])),
        (plan(&[(0, 9.0)]), bundle([BLACK, BLACK])),
        (plan(&[(0, 9.0)]), slotted(Err(PrmReadError::NotPresent))),
        (plan(&[(0, 9.0)]), PreparedTexture::Placeholder),
    ];
    for (plan, texture) in dark {
        let source = model_glow_source(&plan, &[texture]);
        assert!(source.is_dark(), "{source:?}");
    }
    assert!(model_glow_source(&plan(&[]), &[]).is_dark());
}

// An `_e` slot whose texels cannot be read as colour is judged as bright as it
// could be, never as dark.
#[test]
fn an_unreadable_glow_format_is_judged_as_white() {
    let odd = slotted(Ok(PrmSlot {
        format: PrmFormat::R8Unorm,
        width: 1,
        height: 1,
        level_count: 1,
        payload: vec![0],
    }));
    assert_eq!(
        model_glow_source(&plan(&[(0, 2.0)]), &[odd]),
        EmissiveFlashSource::new(2.0, [1.0; 3])
    );
}
