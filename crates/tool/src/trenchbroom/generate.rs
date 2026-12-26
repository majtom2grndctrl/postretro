//! The two files an install generates rather than links: the project's game
//! config, from the SDK's, and, when the project adds FGDs, the
//! `postretro.fgd` that includes Postretro's classes and the project's.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use crate::manifest::FaceDefaults;

use super::json::Json;

pub(super) const CONFIG_FILE: &str = "GameConfig.cfg";
/// The one entity definition file the config names. TrenchBroom loads one
/// per map, and a new map takes the first, so this one carries every class.
pub(super) const FGD_FILE: &str = "postretro.fgd";
/// The SDK's FGD under the name a generated `postretro.fgd` includes.
pub(super) const SDK_FGD_FILE: &str = "postretro-sdk.fgd";
/// TrenchBroom mounts the folder of this name beside the config as its
/// file-system root, so the FGD's `model()` paths resolve under it.
pub(super) const ASSETS_DIR: &str = "assets";

/// The SDK's config with the project's game name, its mod as the search
/// path, `postretro.fgd` as the only definitions, and the project's face
/// defaults. Every other field, `version` included, stays as the SDK wrote
/// it: TrenchBroom 2026.2 reads version 9 only.
pub(super) fn config(
    sdk_config: &str,
    game: &str,
    mod_name: &str,
    faces: &FaceDefaults,
) -> Result<Vec<u8>, String> {
    let mut config = Json::parse(sdk_config)?;
    if !matches!(config, Json::Object(_)) {
        return Err("it is not a JSON object".to_string());
    }
    config.set("name", Json::String(game.to_string()));
    config
        .object_mut("filesystem")
        .set("searchpath", Json::String(mod_name.to_string()));
    config.object_mut("entities").set(
        "definitions",
        Json::Array(vec![Json::String(FGD_FILE.to_string())]),
    );
    if !faces.is_empty() {
        let defaults = config.object_mut("faceattribs").object_mut("defaults");
        let pair = |[u, v]: [f64; 2]| Json::Array(vec![Json::number(u), Json::number(v)]);
        if let Some(offset) = faces.offset {
            defaults.set("offset", pair(offset));
        }
        if let Some(scale) = faces.scale {
            defaults.set("scale", pair(scale));
        }
        if let Some(rotation) = faces.rotation {
            defaults.set("rotation", Json::number(rotation));
        }
    }
    Ok(config.pretty().into_bytes())
}

/// The generated `postretro.fgd`: the SDK's classes, then each project
/// FGD's, by the file names the install links them under. TrenchBroom
/// resolves an `@include` beside the including file.
pub(super) fn fgd(manifest: &str, project_fgds: &[String]) -> Vec<u8> {
    let mut text = format!(
        "// Written by `postretro trenchbroom install` from {manifest}.\n\
         // Every run rewrites it: list your FGDs under `[trenchbroom] definitions`.\n\
         @include \"{SDK_FGD_FILE}\"\n"
    );
    for name in project_fgds {
        text.push_str(&format!("@include \"{name}\"\n"));
    }
    text.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDK: &str = include_str!("../../../../sdk/TrenchBroom/GameConfig.cfg");

    #[test]
    fn config_takes_the_project_fields_and_keeps_every_other_sdk_field() {
        let faces = FaceDefaults {
            scale: Some([2.0, 0.5]),
            offset: None,
            rotation: Some(90.0),
        };
        let bytes = config(SDK, "My Game", "neon", &faces).expect("generates");
        let mut generated: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let mut sdk: serde_json::Value = serde_json::from_str(SDK).unwrap();
        assert_eq!(generated["name"], "My Game");
        assert_eq!(generated["filesystem"]["searchpath"], "neon");
        assert_eq!(
            generated["entities"]["definitions"],
            serde_json::json!(["postretro.fgd"])
        );
        assert_eq!(
            generated["faceattribs"]["defaults"],
            serde_json::json!({"scale": [2, 0.5], "rotation": 90})
        );
        assert_eq!(generated["version"], 9);
        for value in [&mut generated, &mut sdk] {
            value["name"] = serde_json::Value::Null;
            value["filesystem"]["searchpath"] = serde_json::Value::Null;
            value["entities"]["definitions"] = serde_json::Value::Null;
            value["faceattribs"]
                .as_object_mut()
                .unwrap()
                .remove("defaults");
        }
        assert_eq!(generated, sdk);
    }

    /// TrenchBroom's New Map dialog preselects the first format listed.
    #[test]
    fn game_configs_list_valve_first() {
        let generated = config(SDK, "My Game", "neon", &FaceDefaults::default()).unwrap();
        for text in [SDK.as_bytes(), &generated] {
            let config: serde_json::Value = serde_json::from_slice(text).unwrap();
            assert_eq!(
                config["fileformats"],
                serde_json::json!([{"format": "Valve"}, {"format": "Standard"}])
            );
        }
    }

    #[test]
    fn config_without_face_defaults_writes_none() {
        let bytes = config(SDK, "Postretro", "base", &FaceDefaults::default()).unwrap();
        let generated: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(
            generated["faceattribs"].get("defaults").is_none(),
            "{generated}"
        );
    }
}
