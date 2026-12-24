// Graphics-quality tiers and their live `options.*` slot vocabulary.
// See: context/lib/player_options.md §4

use serde::{Deserialize, Serialize};

/// Spot-shadow allocation tier. Changes persist on settle but apply only when
/// the renderer performs a full initialization or installs the next level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowQuality {
    Low,
    Medium,
    #[default]
    High,
}

impl ShadowQuality {
    pub(super) fn slot_value(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub(super) fn from_slot_value(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

/// Volumetric-fog ray-march density tier. Smaller step sizes produce a denser,
/// higher-quality march and can be applied live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FogQuality {
    Low,
    #[default]
    Medium,
    High,
}

impl FogQuality {
    pub(super) fn slot_value(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub(super) fn from_slot_value(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

/// Surface Depth (texel-space parallax) level: off / low / medium / high /
/// very_high / ultra. Applies live: the renderer rewrites every installed
/// material's uniform buffer, with no level reload.
///
/// The levels change how far off relief stays visible and nothing else: each
/// is a multiplier on every material's own fade distance, set in
/// `startup/render_profile.rs`. None lowers the carve depth or the march's step
/// cap. A tier that once did cut the steps read as a shallower carve at grazing
/// angles, a cost lever priced in artifacts.
///
/// Files written while this was an off/on switch carry `"on"`, which loads as
/// `High` and is rewritten as `"high"` on the next save. A settings file is
/// PLAYER DATA, so this is no compatibility shim for a code API
/// (`development_guide.md` §1.6). Scripts cannot write `"on"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceDepthQuality {
    /// Flat: the march never runs, as if no texture had a height map.
    Off,
    Low,
    Medium,
    #[default]
    #[serde(alias = "on")]
    High,
    VeryHigh,
    Ultra,
}

impl SurfaceDepthQuality {
    pub(super) fn slot_value(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::VeryHigh => "very_high",
            Self::Ultra => "ultra",
        }
    }

    pub(super) fn from_slot_value(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "very_high" => Some(Self::VeryHigh),
            "ultra" => Some(Self::Ultra),
            _ => None,
        }
    }
}

/// Fluid reflection cost tier: off / low / medium / high / very_high / ultra.
/// Applies live. `Off` removes both reflection layers, the probe term
/// included; `Low` keeps the probe term alone, with no screen-space layer;
/// medium and above add the screen-space layer by the tier's preset
/// (resolution fraction and march), cheaper the lower the tier.
///
/// A cost lever only: the reflection *style* (pixelated or smooth) is the game
/// author's `render.reflections.style`, never a player option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReflectionQuality {
    Off,
    Low,
    Medium,
    #[default]
    High,
    VeryHigh,
    Ultra,
}

impl ReflectionQuality {
    pub(super) fn slot_value(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::VeryHigh => "very_high",
            Self::Ultra => "ultra",
        }
    }

    pub(super) fn from_slot_value(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "very_high" => Some(Self::VeryHigh),
            "ultra" => Some(Self::Ultra),
            _ => None,
        }
    }
}

/// Scene render resolution: an integer divisor of the surface, or Auto. Applies
/// live and persists; never a per-map key. The render-profile chokepoint
/// translates it, Auto's row cap included, into renderer vocabulary.
///
/// TOML and slot values are the same snake_case names: `auto`, `native`,
/// `half`, `third`, `quarter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderResolution {
    /// Logical resolution on HiDPI, native on 1× displays up to the row cap.
    #[default]
    Auto,
    Native,
    Half,
    Third,
    Quarter,
}

impl RenderResolution {
    pub(super) fn slot_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Native => "native",
            Self::Half => "half",
            Self::Third => "third",
            Self::Quarter => "quarter",
        }
    }

    pub(super) fn from_slot_value(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "native" => Some(Self::Native),
            "half" => Some(Self::Half),
            "third" => Some(Self::Third),
            "quarter" => Some(Self::Quarter),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::{EngineStateValueType, engine_state_catalog};

    fn catalog_enum_values(wire_name: &str) -> Vec<&'static str> {
        let catalog = engine_state_catalog().expect("built-in catalog is valid");
        let entry = catalog
            .entries()
            .iter()
            .find(|entry| entry.wire_name == wire_name)
            .unwrap_or_else(|| panic!("catalog declares {wire_name}"));
        match entry.value_type {
            EngineStateValueType::Enum { values } => values.to_vec(),
            other => panic!("{wire_name} must be an enum, got {other:?}"),
        }
    }

    // Drift guard: the catalog's allowed values and the slot parser are two
    // hand-written lists; each must name exactly the other's set.
    #[test]
    fn render_resolution_catalog_values_round_trip_through_slot_parser() {
        let values = catalog_enum_values("options.renderResolution");
        for value in &values {
            assert_eq!(
                RenderResolution::from_slot_value(value).map(RenderResolution::slot_value),
                Some(*value),
                "catalog value `{value}` must parse and round-trip"
            );
        }
        // Exhaustive match (no `_`): adding a variant fails to compile here
        // until it is also checked against the catalog list.
        let variants = [
            RenderResolution::Auto,
            RenderResolution::Native,
            RenderResolution::Half,
            RenderResolution::Third,
            RenderResolution::Quarter,
        ];
        for variant in variants {
            match variant {
                RenderResolution::Auto
                | RenderResolution::Native
                | RenderResolution::Half
                | RenderResolution::Third
                | RenderResolution::Quarter => {}
            }
            assert!(
                values.contains(&variant.slot_value()),
                "variant {variant:?} (`{}`) missing from the catalog's allowed values",
                variant.slot_value()
            );
        }
        assert_eq!(values.len(), variants.len(), "catalog has extra values");
    }

    // The same drift guard for the Surface Depth levels.
    #[test]
    fn surface_depth_quality_catalog_values_round_trip_through_slot_parser() {
        let values = catalog_enum_values("options.surfaceDepthQuality");
        for value in &values {
            assert_eq!(
                SurfaceDepthQuality::from_slot_value(value).map(SurfaceDepthQuality::slot_value),
                Some(*value),
                "catalog value `{value}` must parse and round-trip"
            );
        }
        // Exhaustive match (no `_`): adding a variant fails to compile here
        // until it is also checked against the catalog list.
        let variants = [
            SurfaceDepthQuality::Off,
            SurfaceDepthQuality::Low,
            SurfaceDepthQuality::Medium,
            SurfaceDepthQuality::High,
            SurfaceDepthQuality::VeryHigh,
            SurfaceDepthQuality::Ultra,
        ];
        for variant in variants {
            match variant {
                SurfaceDepthQuality::Off
                | SurfaceDepthQuality::Low
                | SurfaceDepthQuality::Medium
                | SurfaceDepthQuality::High
                | SurfaceDepthQuality::VeryHigh
                | SurfaceDepthQuality::Ultra => {}
            }
            assert!(
                values.contains(&variant.slot_value()),
                "variant {variant:?} (`{}`) missing from the catalog's allowed values",
                variant.slot_value()
            );
        }
        assert_eq!(values.len(), variants.len(), "catalog has extra values");
    }

    // The same drift guard for the reflection tier, whose catalog list and
    // slot parser are hand-written too.
    #[test]
    fn reflection_quality_catalog_values_round_trip_through_slot_parser() {
        let values = catalog_enum_values("options.reflectionQuality");
        for value in &values {
            assert_eq!(
                ReflectionQuality::from_slot_value(value).map(ReflectionQuality::slot_value),
                Some(*value),
                "catalog value `{value}` must parse and round-trip"
            );
        }
        // Exhaustive match (no `_`): adding a variant fails to compile here
        // until it is also checked against the catalog list.
        let variants = [
            ReflectionQuality::Off,
            ReflectionQuality::Low,
            ReflectionQuality::Medium,
            ReflectionQuality::High,
            ReflectionQuality::VeryHigh,
            ReflectionQuality::Ultra,
        ];
        for variant in variants {
            match variant {
                ReflectionQuality::Off
                | ReflectionQuality::Low
                | ReflectionQuality::Medium
                | ReflectionQuality::High
                | ReflectionQuality::VeryHigh
                | ReflectionQuality::Ultra => {}
            }
            assert!(
                values.contains(&variant.slot_value()),
                "variant {variant:?} (`{}`) missing from the catalog's allowed values",
                variant.slot_value()
            );
        }
        assert_eq!(values.len(), variants.len(), "catalog has extra values");
    }
}
