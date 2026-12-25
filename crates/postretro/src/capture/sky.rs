// Capture-only sky: the example rooftop on a map's sky faces, held at fixed control values.
// See: context/lib/rendering_pipeline.md §7.8 (Frame capture)

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use glam::Vec3;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::sky::source::{ROOFTOP_TEXTURE, rooftop};
use postretro_render_cpu::sky::{LayerKind, LevelSky};
use serde::Deserialize;

/// What a scene changes about the example sky. Capture runs no scripts, so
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
    /// `false` draws what a tile's class says cannot show. The frame is the
    /// same; only its cost differs.
    pub(crate) skipping: Option<bool>,
}

impl CaptureSky {
    /// The level's sky under this scene's changes, or `None` on a map with no
    /// sky face. A scene that names a sky such a map lacks is a mistake.
    pub(super) fn level_sky(
        scene: Option<&Self>,
        world: &LevelWorld,
        content_root: &Path,
    ) -> Result<Option<LevelSky>> {
        let worn = world
            .texture_names
            .iter()
            .position(|name| name == ROOFTOP_TEXTURE);
        let anchor = worn.and_then(|texture| anchor_of(world, texture as u32));
        let (Some(texture), Some(anchor)) = (worn, anchor) else {
            if scene.is_some() {
                bail!("[Capture] the scene sets a sky, but no face wears `{ROOFTOP_TEXTURE}`");
            }
            return Ok(None);
        };
        let mut sky = rooftop(&content_root.join("textures/skies"), anchor, texture as u32)
            .map_err(|error| anyhow!("[Capture] {error}"))?;
        if let Some(scene) = scene {
            scene.change(&mut sky)?;
        }
        Ok(Some(sky))
    }

    fn change(&self, sky: &mut LevelSky) -> Result<()> {
        for (name, &value) in &self.controls {
            let known = sky.controls.iter().any(|control| &control.name == name);
            if !known || !(0.0..=1.0).contains(&value) {
                bail!("[Capture] sky control `{name}` = {value}: no such control, or not in 0..=1");
            }
        }
        for sky in &mut sky.skies {
            if let Some(tilt) = self.deck_tilt {
                for layer in &mut sky.layers {
                    let moves = layer.speed.from != 0.0;
                    if let LayerKind::Overhead { tilt: held, .. } = &mut layer.kind
                        && moves
                    {
                        *held = tilt;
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
        Ok(())
    }

    /// The value of every control of `sky`, in its order.
    pub(super) fn values(&self, sky: &LevelSky) -> Vec<f32> {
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

/// The middle of the bounds of the faces wearing `texture`.
fn anchor_of(world: &LevelWorld, texture: u32) -> Option<Vec3> {
    let mut bounds: Option<(Vec3, Vec3)> = None;
    for leaf in &world.bvh.leaves {
        if leaf.material_bucket_id == texture {
            let (low, high) = (Vec3::from(leaf.aabb_min), Vec3::from(leaf.aabb_max));
            bounds = Some(bounds.map_or((low, high), |(min, max)| (min.min(low), max.max(high))));
        }
    }
    bounds.map(|(low, high)| (low + high) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> LevelSky {
        let skies = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/textures/skies");
        rooftop(&skies, Vec3::ZERO, 0).expect("the example sky's images decode")
    }

    fn scene(json: &str) -> CaptureSky {
        serde_json::from_str(json).expect("the sky block parses")
    }

    #[test]
    fn a_scene_keeps_the_layers_it_names_and_tilts_only_the_drifting_decks() {
        let mut sky = example();
        scene(r#"{ "layers": [0, 2, 5], "deck_tilt": 20.0 }"#)
            .change(&mut sky)
            .expect("the scene fits the sky");
        let tilts: Vec<Option<f32>> = sky.skies[0]
            .layers
            .iter()
            .map(|layer| match layer.kind {
                LayerKind::Overhead { tilt, .. } => Some(tilt),
                LayerKind::Horizon { .. } => None,
            })
            .collect();
        assert_eq!(tilts, [Some(0.0), Some(20.0), None]);
    }

    #[test]
    fn a_scene_naming_what_the_sky_lacks_is_refused() {
        for json in [
            r#"{ "controls": { "powre": 0.5 } }"#,
            r#"{ "controls": { "power": 1.5 } }"#,
            r#"{ "layers": [9] }"#,
            r#"{ "layers": [] }"#,
        ] {
            assert!(scene(json).change(&mut example()).is_err(), "{json}");
        }
    }

    #[test]
    fn a_control_a_scene_leaves_out_holds_its_start() {
        let sky = example();
        let values = scene(r#"{ "controls": { "power": 0.5 } }"#).values(&sky);
        let mut expected = sky.start_values();
        expected[0] = 0.5;
        assert_eq!(values, expected);
    }
}
