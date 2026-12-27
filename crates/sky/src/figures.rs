// What one baked sky holds, counted for the Build Summary.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::BTreeSet;
use std::fmt;

use postretro_level_format::sky::{
    DrivenNumber, SKIP_EMPTY, SKIP_SOLID, SkyHelper, SkyHelperRule, SkySection,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkyFigures {
    pub layers: usize,
    pub controls: usize,
    /// Each image counted once, though another sky may share it.
    pub decoded_bytes: u64,
    pub stored_bytes: u64,
    pub tiles: usize,
    pub empty_tiles: usize,
    pub solid_tiles: usize,
}

impl SkyFigures {
    /// `sky` indexes the section's skies.
    pub fn of(section: &SkySection, sky: usize) -> Self {
        let sky = &section.skies[sky];
        let mut figures = Self {
            layers: sky.layers.len(),
            ..Self::default()
        };
        let mut images = BTreeSet::new();
        let mut controls: BTreeSet<u8> = sky.city_glow_strength.control.into_iter().collect();
        for layer in &sky.layers {
            images.extend(layer.images().map(|(image, _)| image));
            let DrivenNumber { control, .. } = layer.speed;
            controls.extend(control);
            controls.extend(layer.glow.iter().chain(&layer.visible).filter_map(moved_by));
            let of = |class| layer.skip.iter().filter(|&&tile| tile == class).count();
            figures.tiles += layer.skip.len();
            figures.empty_tiles += of(SKIP_EMPTY);
            figures.solid_tiles += of(SKIP_SOLID);
        }
        figures.controls = controls.len();
        for image in images {
            let image = &section.images[usize::from(image)];
            figures.decoded_bytes += image.decoded_bytes();
            figures.stored_bytes += image.stored.len() as u64;
        }
        figures
    }
}

fn moved_by(helper: &SkyHelper) -> Option<u8> {
    match helper.rule {
        SkyHelperRule::DrivenBy { control, .. } | SkyHelperRule::Streak { control, .. } => {
            Some(control)
        }
        SkyHelperRule::Blink { .. } => None,
    }
}

impl fmt::Display for SkyFigures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let share = |tiles: usize| 100.0 * tiles as f64 / self.tiles.max(1) as f64;
        write!(
            f,
            "{} layer(s), {} control(s), images {} bytes decoded and {} stored, tiles {:.0}% \
             empty and {:.0}% solid",
            self.layers,
            self.controls,
            self.decoded_bytes,
            self.stored_bytes,
            share(self.empty_tiles),
            share(self.solid_tiles),
        )
    }
}
