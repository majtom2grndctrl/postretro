// A glTF material's bundle key and glow strength.
// See: context/lib/build_pipeline.md §Baked texture mips · context/lib/resource_management.md §4.5, §7

use std::path::Path;

use postretro_level_format::emissive::EMISSIVE_VALUE_CEILING;
use postretro_level_format::gltf_resolve::resolve_material_base_color_path;
use postretro_level_format::model_bundle::ModelBundle;
use postretro_level_format::prm::cache_filename_for_key;

/// What a primitive's material resolves to before the parse.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModelMaterial {
    /// 64-char hex `.prm` key of the bundle beside the base-color PNG, or the
    /// all-zero sentinel when no bundle resolves.
    pub key: String,
    /// Glow strength: `extras.emissive`, defaulted and clamped as a
    /// `materials.toml` entry is, and 0 for a bundle without `_e`.
    pub emissive_strength: f32,
}

/// The all-zero cache key, hex-encoded (64 chars). The shared `.prm` convention
/// treats it as the "no source PNG" sentinel and binds a silent placeholder.
pub(crate) fn zero_material_key() -> String {
    "0".repeat(64)
}

/// Resolve `material`'s bundle beside its base-color PNG and its glow strength.
///
/// The key is the one the baker writes the bundle to (`ModelBundle::key`).
/// Degrades to the zero sentinel, never an error: a material with no
/// filesystem base-color PNG, or one that cannot be read, silently; a sibling
/// that resolves but cannot be read, with a warning, since no bake of that
/// bundle can exist either.
pub(crate) fn resolve_model_material(
    material: &gltf::Material,
    parent_dir: &Path,
    model: &str,
) -> ModelMaterial {
    let label = material_label(material);
    let bundle = resolve_material_base_color_path(material, parent_dir).and_then(|base_color| {
        match ModelBundle::read(&base_color) {
            Ok(bundle) => Some(bundle),
            Err(error) if error.path == base_color => None,
            Err(error) => {
                log::warn!(
                    "[Model] {model} material {label}: {error}; the material renders \
                     placeholders"
                );
                None
            }
        }
    });
    let has_emissive = bundle.as_ref().is_some_and(ModelBundle::has_emissive);
    warn_retired_flicker(material.extras(), model, &label);
    ModelMaterial {
        key: bundle
            .map(|bundle| cache_filename_for_key(&bundle.key()))
            .unwrap_or_else(zero_material_key),
        emissive_strength: read_emissive_strength(material.extras(), has_emissive, model, &label),
    }
}

/// `extras.emissiveFlicker` once animated a material's glow. It does nothing
/// now, whatever its value: a script declares the glow instead.
fn warn_retired_flicker(extras: &gltf::json::Extras, model: &str, label: &str) {
    let carries_key = extras
        .as_ref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw.get()).ok())
        .is_some_and(|value| value.get("emissiveFlicker").is_some());
    if carries_key {
        log::warn!(
            "[Model] {model} material {label}: extras.emissiveFlicker is retired and does \
             nothing; remove it and declare a `glow` in script, such as `glow.flicker`"
        );
    }
}

fn material_label(material: &gltf::Material) -> String {
    match (material.name(), material.index()) {
        (Some(name), _) => format!("'{name}'"),
        (None, Some(index)) => format!("#{index}"),
        (None, None) => "(default)".to_string(),
    }
}

/// `extras.emissive`, read as a `materials.toml` `emissive` entry is: absent
/// takes the default (1 with `_e`, 0 without); negative reads 0, non-finite or
/// non-number the default, above the ceiling the ceiling, each warning. A
/// value on a bundle without `_e` warns and reads 0.
fn read_emissive_strength(
    extras: &gltf::json::Extras,
    has_emissive: bool,
    model: &str,
    label: &str,
) -> f32 {
    let default = if has_emissive { 1.0 } else { 0.0 };
    let Some(raw) = extras.as_ref() else {
        return default;
    };
    let value = match serde_json::from_str::<serde_json::Value>(raw.get()) {
        Ok(serde_json::Value::Object(mut fields)) => match fields.remove("emissive") {
            Some(value) => value,
            None => return default,
        },
        Ok(_) => return default,
        Err(error) => {
            log::warn!(
                "[Model] {model} material {label}: extras do not parse ({error}); emissive \
                 takes its default"
            );
            return default;
        }
    };
    if !has_emissive {
        log::warn!(
            "[Model] {model} material {label}: extras.emissive {value} on a texture with no \
             _e map; reading 0"
        );
        return 0.0;
    }
    let Some(number) = value.as_f64() else {
        log::warn!(
            "[Model] {model} material {label}: extras.emissive must be a number, found \
             {value}; reading the default {default}"
        );
        return default;
    };
    if !number.is_finite() {
        log::warn!(
            "[Model] {model} material {label}: extras.emissive {number} is not finite; \
             reading the default {default}"
        );
        return default;
    }
    if number < 0.0 {
        log::warn!(
            "[Model] {model} material {label}: extras.emissive {number} is negative; reading 0"
        );
        return 0.0;
    }
    if number > f64::from(EMISSIVE_VALUE_CEILING) {
        log::warn!(
            "[Model] {model} material {label}: extras.emissive {number} is above the ceiling \
             {EMISSIVE_VALUE_CEILING}; reading {EMISSIVE_VALUE_CEILING}"
        );
        return EMISSIVE_VALUE_CEILING;
    }
    // `-0` is not negative; adding 0 stores it as 0.
    number as f32 + 0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Level;
    use postretro_level_format::bundle_key::{
        BUNDLE_SIBLING_SUFFIXES, BundleSources, bundle_hash_for,
    };
    use postretro_test_log_capture::LogCapture;

    fn document(extras: &str) -> gltf::Gltf {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},
                "images":[{{"uri":"rifle.png"}}],
                "textures":[{{"source":0}}],
                "materials":[{{"name":"body",
                    "pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}{extras}}}]}}"#
        );
        gltf::Gltf::from_slice(json.as_bytes()).expect("fixture parses")
    }

    fn resolve(dir: &Path, extras: &str) -> ModelMaterial {
        let gltf = document(extras);
        let material = gltf.materials().next().unwrap();
        resolve_model_material(&material, dir, "model.gltf")
    }

    fn scratch(label: &str, siblings: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::Builder::new()
            .prefix(&format!("postretro_model_material_{label}"))
            .tempdir()
            .unwrap();
        std::fs::write(dir.path().join("rifle.png"), b"rifle-png").unwrap();
        for suffix in siblings {
            std::fs::write(
                dir.path().join(format!("rifle{suffix}.png")),
                suffix.as_bytes(),
            )
            .unwrap();
        }
        dir
    }

    #[test]
    fn material_key_without_siblings_is_the_base_color_hash() {
        let dir = scratch("diffuse", &[]);
        let material = resolve(dir.path(), "");
        assert_eq!(
            material.key,
            cache_filename_for_key(blake3::hash(b"rifle-png").as_bytes())
        );
        assert_eq!(material.emissive_strength, 0.0);
    }

    #[test]
    fn material_key_with_siblings_is_the_complete_bundle_key() {
        let dir = scratch("full", &BUNDLE_SIBLING_SUFFIXES);
        let material = resolve(dir.path(), "");
        let expected = bundle_hash_for(&BundleSources {
            diffuse: Some(b"rifle-png"),
            specular: Some(b"_s"),
            normal: Some(b"_n"),
            emissive: Some(b"_e"),
            height: Some(b"_h"),
            smoothness: Some(b"_p"),
            tint: Some(b"_t"),
            ..Default::default()
        });
        assert_eq!(material.key, cache_filename_for_key(&expected));
        assert_eq!(material.emissive_strength, 1.0, "`_e` defaults to 1");
    }

    #[test]
    fn material_without_a_base_color_file_takes_the_zero_key_silently() {
        let dir = tempfile::tempdir().unwrap();
        let capture = LogCapture::start();
        let material = resolve(dir.path(), "");
        assert_eq!(material.key, zero_material_key());
        assert!(
            capture
                .records()
                .iter()
                .all(|record| record.level != Level::Warn)
        );
    }

    #[test]
    fn material_emissive_reads_and_clamps_extras_as_materials_toml_does() {
        let dir = scratch("emissive", &["_e"]);
        let extras = |value: &str| format!(r#","extras":{{"emissive":{value}}}"#);
        assert_eq!(resolve(dir.path(), &extras("2.5")).emissive_strength, 2.5);
        assert_eq!(resolve(dir.path(), &extras("0")).emissive_strength, 0.0);
        assert_eq!(resolve(dir.path(), &extras("-0.0")).emissive_strength, 0.0);
        assert!(
            resolve(dir.path(), &extras("-0.0"))
                .emissive_strength
                .is_sign_positive()
        );
        assert_eq!(
            resolve(dir.path(), r#","extras":{"tags":["x"]}"#).emissive_strength,
            1.0,
            "absent reads the default"
        );

        for (value, expected, warning) in [
            ("-3", 0.0, "is negative"),
            ("65", EMISSIVE_VALUE_CEILING, "above the ceiling"),
            ("1e300", EMISSIVE_VALUE_CEILING, "above the ceiling"),
            (r#""bright""#, 1.0, "must be a number"),
            ("null", 1.0, "must be a number"),
            ("[2]", 1.0, "must be a number"),
        ] {
            let capture = LogCapture::start();
            assert_eq!(
                resolve(dir.path(), &extras(value)).emissive_strength,
                expected,
                "extras.emissive {value}"
            );
            capture.assert_logged_once(Level::Warn, warning);
        }
    }

    #[test]
    fn material_emissive_on_a_bundle_without_e_warns_and_reads_zero() {
        let dir = scratch("no_e", &["_n"]);
        let capture = LogCapture::start();
        let material = resolve(dir.path(), r#","extras":{"emissive":4}"#);
        assert_eq!(material.emissive_strength, 0.0);
        capture.assert_logged_once(Level::Warn, "no _e map");
    }

    #[test]
    fn material_carrying_the_retired_flicker_key_warns_and_keeps_its_strength() {
        let dir = scratch("retired", &["_e"]);
        for value in ["true", "false"] {
            let capture = LogCapture::start();
            let extras = format!(r#","extras":{{"emissive":3,"emissiveFlicker":{value}}}"#);
            assert_eq!(resolve(dir.path(), &extras).emissive_strength, 3.0);
            capture.assert_logged_once(Level::Warn, "declare a `glow`");
        }
        let capture = LogCapture::start();
        resolve(dir.path(), r#","extras":{"emissive":3}"#);
        assert!(
            capture
                .records()
                .iter()
                .all(|record| record.level != Level::Warn)
        );
    }

    #[test]
    fn material_lookup_skips_a_directory_spelled_like_a_sibling() {
        let dir = scratch("dir_sibling", &[]);
        std::fs::create_dir_all(dir.path().join("rifle_n.png")).unwrap();
        let material = resolve(dir.path(), "");
        assert_eq!(
            material.key,
            cache_filename_for_key(blake3::hash(b"rifle-png").as_bytes()),
            "a directory is no sibling"
        );
    }
}
