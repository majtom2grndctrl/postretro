//! The SDK's TrenchBroom game config, embedded at build time, so a checkout
//! build and a bundle read the same text whatever sits beside the binary.
//! Read verbs take from it what TrenchBroom shows the author: which brush
//! classes draw see-through, and which texture names it hides.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use std::sync::OnceLock;

use serde_json::Value;

use super::select::glob::Glob;

const GAME_CONFIG: &str = include_str!("../../../../sdk/TrenchBroom/GameConfig.cfg");

pub(crate) struct GameConfig {
    /// Classname patterns of the brush tags marked `transparent`.
    transparent: Vec<Glob>,
    /// `materials.excludes`: names TrenchBroom hides from its browser and
    /// never loads.
    excludes: Vec<Glob>,
}

impl GameConfig {
    fn parse(text: &str) -> Self {
        let config: Value = serde_json::from_str(text).expect("the SDK game config is JSON");
        let strings = |value: Option<&Value>| -> Vec<String> {
            value
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        let transparent = config["tags"]["brush"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|tag| tag["match"] == "classname")
            .filter(|tag| {
                strings(tag.get("attribs"))
                    .iter()
                    .any(|attrib| attrib == "transparent")
            })
            .filter_map(|tag| tag["pattern"].as_str())
            .map(Glob::new)
            .collect();
        let excludes = strings(config["materials"].get("excludes"))
            .iter()
            .map(|pattern| Glob::new(pattern))
            .collect();
        Self {
            transparent,
            excludes,
        }
    }

    pub(crate) fn get() -> &'static Self {
        static CONFIG: OnceLock<GameConfig> = OnceLock::new();
        CONFIG.get_or_init(|| Self::parse(GAME_CONFIG))
    }

    /// Whether TrenchBroom draws brushes of this class see-through.
    pub(crate) fn is_transparent(&self, classname: &str) -> bool {
        self.transparent
            .iter()
            .any(|pattern| pattern.matches(classname))
    }

    /// Whether TrenchBroom hides a texture of this name, a surface map
    /// such as `_n` or `_e`.
    pub(crate) fn excludes(&self, texture: &str) -> bool {
        self.excludes.iter().any(|pattern| pattern.matches(texture))
    }
}

#[cfg(test)]
mod tests {
    use super::GameConfig;

    #[test]
    fn the_embedded_config_tags_volumes_and_hides_surface_maps() {
        let config = GameConfig::get();
        for class in [
            "map_region",
            "fog_volume",
            "trigger_volume",
            "trigger_teleport",
            "ghost_link",
        ] {
            assert!(config.is_transparent(class), "{class}");
        }
        for class in ["func_door", "worldspawn", "func_group", "kinematic_mover"] {
            assert!(!config.is_transparent(class), "{class}");
        }
        assert!(config.excludes("metal/crate_n"));
        assert!(config.excludes("neon/glow_e"));
        assert!(!config.excludes("metal/crate"));
    }
}
