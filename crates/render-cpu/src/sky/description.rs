// A level's skies as they draw: the level's own records, and what was learnt of its images as they passed.
// See: context/lib/resource_management.md §4.9

use postretro_level_format::sky::{
    DrivenNumber, SkyControl, SkyImage, SkyImageFormat, SkyRecord, SkySection, SkyTexture,
};
pub use postretro_level_format::sky::{
    MAX_SKY_HELPERS as MAX_HELPERS, MAX_SKY_LAYERS as MAX_LAYERS, SkyTransition as Transition,
};
use postretro_level_loader::{DecodedSkies, decode_skies};

/// Every sky of one level, less the texels of its images.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LevelSky {
    pub controls: Vec<SkyControl>,
    pub skies: Vec<SkyRecord>,
    /// Parallel to the section's images. No layer names a damaged one.
    pub images: Vec<ImageFacts>,
    /// Which textures wear which sky.
    pub textures: Vec<SkyTexture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageFacts {
    pub width: u32,
    pub height: u32,
    /// Some texel is neither clear nor solid.
    pub soft: bool,
}

impl LevelSky {
    /// `section`'s skies, less the layers whose images are damaged. Each image
    /// goes to `take` with its place in the section's table, and is dropped
    /// before the next is decoded.
    pub fn read(section: &SkySection, mut take: impl FnMut(u16, &SkyImage)) -> Self {
        let mut images: Vec<ImageFacts> = section
            .images
            .iter()
            .map(|image| ImageFacts {
                width: image.width.into(),
                height: image.height.into(),
                soft: false,
            })
            .collect();
        let DecodedSkies {
            controls,
            skies,
            textures,
        } = decode_skies(section, |index, image| {
            images[usize::from(index)].soft = is_soft(&image);
            take(index, &image);
        });
        Self {
            controls,
            skies,
            images,
            textures,
        }
    }

    /// The sky texture `texture` wears.
    pub fn sky_of(&self, texture: u32) -> Option<usize> {
        self.textures
            .iter()
            .find(|worn| worn.texture == texture)
            .map(|worn| usize::from(worn.sky))
    }

    /// The index of the control called `name`.
    pub fn control(&self, name: &str) -> Option<usize> {
        self.controls
            .iter()
            .position(|control| control.name == name)
    }

    /// Every control at the value the level opens with.
    pub fn start_values(&self) -> Vec<f32> {
        self.controls.iter().map(|control| control.start).collect()
    }
}

fn is_soft(image: &SkyImage) -> bool {
    let soft = |texel: &[u8; 4]| texel[3] != 0 && texel[3] != u8::MAX;
    image.format == SkyImageFormat::Colour && image.bytes.as_chunks().0.iter().any(soft)
}

/// `number` as the level's controls stand.
pub fn driven_number(number: DrivenNumber, controls: &[f32]) -> f32 {
    let Some(control) = number.control else {
        return number.to;
    };
    number.from + (number.to - number.from) * control_value(controls, control)
}

/// A control's value, 1 for one the level lacks: the whole sky.
pub fn control_value(controls: &[f32], control: u8) -> f32 {
    controls
        .get(usize::from(control))
        .map_or(1.0, |value| value.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_driven_number_is_from_at_zero_and_to_at_one() {
        let number = DrivenNumber {
            control: Some(1),
            from: 0.14,
            to: 3.0,
        };
        let at = |value| driven_number(number, &[0.5, value]);
        assert!((at(0.0) - 0.14).abs() < 1.0e-6);
        assert!((at(1.0) - 3.0).abs() < 1.0e-6);
        assert!((at(0.5) - 1.57).abs() < 1.0e-6);
        let fixed = driven_number(DrivenNumber::fixed(8.0), &[]);
        assert!((fixed - 8.0).abs() < 1.0e-6);
    }
}
