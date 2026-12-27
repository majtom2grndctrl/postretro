// Capture-only changes to a level's skies: control values held by hand, and what a measurement leaves out.
// See: context/lib/rendering_pipeline.md §7.8 (Frame capture)

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use postretro_level_format::sky::{SkyLayerKind, SkySection};
use serde::Deserialize;

/// What a scene changes about the level's skies. Capture runs no scripts, so
/// `controls` stands in for them; the rest is for measuring.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct CaptureSky {
    /// Control values by name. One not named holds its start value.
    #[serde(default)]
    pub(crate) controls: BTreeMap<String, f32>,
    /// The layers to keep, farthest 0. Omitted keeps all.
    pub(crate) layers: Option<Vec<usize>>,
    /// The `tilt` every moving overhead layer takes, in degrees.
    pub(crate) deck_tilt: Option<f32>,
    /// `false` draws what the skip map says cannot show. The frame is the
    /// same; only its cost differs.
    pub(crate) skipping: Option<bool>,
}

impl CaptureSky {
    /// The level's skies under this scene's changes. A scene that names a sky
    /// on a level without one is a mistake.
    pub(super) fn changed(&self, sky: Option<&SkySection>) -> Result<SkySection> {
        let Some(sky) = sky else {
            bail!("[Capture] the scene sets a sky, but no face of its level wears one");
        };
        for (name, &value) in &self.controls {
            let known = sky.controls.iter().any(|control| &control.name == name);
            if !known || !(0.0..=1.0).contains(&value) {
                bail!("[Capture] sky control `{name}` = {value}: no such control, or not in 0..=1");
            }
        }
        let mut sky = sky.clone();
        for sky in &mut sky.skies {
            if let Some(degrees) = self.deck_tilt {
                for layer in &mut sky.layers {
                    let moves = layer.speed.from != 0.0;
                    if let SkyLayerKind::Overhead { tilt, .. } = &mut layer.kind
                        && moves
                    {
                        *tilt = degrees;
                    }
                }
            }
            if let Some(kept) = &self.layers {
                let count = sky.layers.len();
                if kept.is_empty() || kept.iter().any(|&layer| layer >= count) {
                    bail!("[Capture] sky layers {kept:?} are not among the sky's {count}");
                }
                let mut index = 0;
                sky.layers.retain(|_| {
                    index += 1;
                    kept.contains(&(index - 1))
                });
            }
        }
        Ok(sky)
    }

    /// The value of every control of `sky`, in its order.
    pub(super) fn values(&self, sky: &SkySection) -> Vec<f32> {
        sky.controls
            .iter()
            .map(|control| {
                self.controls
                    .get(&control.name)
                    .copied()
                    .unwrap_or(control.start)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_render_cpu::sky::test_fixtures::every_rule;

    /// Six layers: two sheets that drift, one at rest, three on the horizon.
    fn level() -> SkySection {
        every_rule(0.0).level()
    }

    fn scene(json: &str) -> CaptureSky {
        serde_json::from_str(json).expect("the sky block parses")
    }

    fn tilts(sky: &SkySection) -> Vec<Option<f32>> {
        let layers = sky.skies[0].layers.iter();
        layers
            .map(|layer| match layer.kind {
                SkyLayerKind::Overhead { tilt, .. } => Some(tilt),
                SkyLayerKind::Horizon { .. } => None,
            })
            .collect()
    }

    #[test]
    fn a_scene_tilts_only_the_drifting_decks() {
        let level = level();
        let changed = scene(r#"{ "deck_tilt": 20.0 }"#)
            .changed(Some(&level))
            .expect("the scene fits the sky");
        let (before, after) = (tilts(&level), tilts(&changed));
        let mut drifting = 0;
        for (index, layer) in level.skies[0].layers.iter().enumerate() {
            let drifts = before[index].is_some() && layer.speed.from != 0.0;
            let expected = if drifts { Some(20.0) } else { before[index] };
            assert_eq!(after[index], expected, "layer {index}");
            drifting += u32::from(drifts);
        }
        assert!(drifting > 0, "the fixture has a deck that drifts");
    }

    #[test]
    fn a_scene_keeps_the_layers_it_names_and_the_level_keeps_its_own() {
        let level = level();
        let changed = scene(r#"{ "layers": [0, 2] }"#)
            .changed(Some(&level))
            .expect("the scene fits the sky");
        let whole = &level.skies[0].layers;
        assert_eq!(
            changed.skies[0].layers,
            [whole[0].clone(), whole[2].clone()]
        );
        assert_eq!(changed.images, level.images);
    }

    #[test]
    fn a_scene_naming_what_the_sky_lacks_is_refused() {
        let level = level();
        let known = &level.controls[0].name;
        for json in [
            r#"{ "controls": { "nosuch": 0.5 } }"#.to_owned(),
            format!(r#"{{ "controls": {{ "{known}": 1.5 }} }}"#),
            r#"{ "layers": [90] }"#.to_owned(),
            r#"{ "layers": [] }"#.to_owned(),
        ] {
            assert!(scene(&json).changed(Some(&level)).is_err(), "{json}");
        }
        assert!(scene("{}").changed(Some(&level)).is_ok());
        assert!(scene("{}").changed(None).is_err(), "a level with no sky");
    }

    #[test]
    fn a_control_a_scene_leaves_out_holds_its_start() {
        let level = level();
        let known = &level.controls[0].name;
        let values = scene(&format!(r#"{{ "controls": {{ "{known}": 0.5 }} }}"#)).values(&level);
        let mut expected: Vec<f32> = level.controls.iter().map(|held| held.start).collect();
        expected[0] = 0.5;
        assert_eq!(values, expected);
    }
}
