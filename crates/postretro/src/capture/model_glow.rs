// Capture-only model glow: a scene declares one looping glow for its props and
// the time to show it at, since capture runs no script that could.
// See: context/lib/rendering_pipeline.md §7.8 (Frame capture, Model glow)

use postretro_ai::AiRuntime;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{ComponentKind, DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{GLOW_WHITE, GlowColor, GlowCurve, GlowDescriptor};
use postretro_model::ModelHandle;
use postretro_render_cpu::emissive_flash::EmissiveFlashSource;
use serde::Deserialize;

use crate::model_glow::{FrameShots, GlowFrame, ModelGlow, WeaponStates};

/// The glow every placed prop declares, as `glow.curve` would: samples spaced
/// evenly over the period, looping, each prop at its own phase. One sample
/// holds steady.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) struct CaptureModelGlow {
    pub(crate) strength: Vec<f32>,
    #[serde(default = "default_period_ms")]
    pub(crate) period_ms: f32,
    #[serde(default = "white")]
    pub(crate) color: GlowColor,
    /// How long the glow has run at the captured instant.
    #[serde(default)]
    pub(crate) time_ms: f32,
}

const fn default_period_ms() -> f32 {
    1000.0
}

const fn white() -> GlowColor {
    GLOW_WHITE
}

impl CaptureModelGlow {
    /// The script surface's own ranges.
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self.strength.is_empty() {
            return Err("strength needs at least one sample");
        }
        if !self.strength.iter().all(|s| s.is_finite() && *s >= 0.0) {
            return Err("strength samples must be finite and at least 0");
        }
        if !(self.period_ms.is_finite() && self.period_ms > 0.0) {
            return Err("period_ms must be finite and above 0");
        }
        if !self.color.iter().all(|c| (0.0..=1.0).contains(c)) {
            return Err("color channels must be in 0..=1");
        }
        if !(self.time_ms.is_finite() && self.time_ms >= 0.0) {
            return Err("time_ms must be finite and at least 0");
        }
        Ok(())
    }

    fn descriptor(&self) -> GlowDescriptor {
        GlowDescriptor::Curve(GlowCurve {
            period_ms: self.period_ms,
            strength: self.strength.as_slice().into(),
            play_count: None,
            color: self.color,
        })
    }
}

/// The glows capture's props draw: the scene's, or none, which leaves every
/// material as authored. Never limited, since a still cannot flash. Capture
/// loads no descriptors and runs no weapons, so no other glow can show.
pub(super) fn resolve_capture_glows(
    registry: &mut EntityRegistry,
    scene: Option<&CaptureModelGlow>,
    source_of: &dyn Fn(&ModelHandle) -> Option<EmissiveFlashSource>,
) -> anyhow::Result<ModelGlow> {
    let mut glows = ModelGlow::default();
    let Some(scene) = scene else {
        return Ok(glows);
    };
    let props: Vec<EntityId> = registry
        .iter_with_kind(ComponentKind::Mesh)
        .map(|(id, _)| id)
        .collect();
    for id in props {
        let mut mesh = registry.get_component::<MeshComponent>(id)?.clone();
        mesh.glow = Some(scene.descriptor());
        registry.set_component(id, mesh)?;
    }
    let content = DataRegistry::default();
    let ai = AiRuntime::new();
    // A glow's clock starts on the frame that first resolves it.
    for anim_time in [0.0, f64::from(scene.time_ms) / 1000.0] {
        glows.resolve(&GlowFrame {
            registry,
            content: &content,
            weapons: &WeaponStates::new(registry, None, ai.weapons(), None),
            replication: None,
            first_person: Default::default(),
            shots: FrameShots::default(),
            anim_time,
            limiter: None,
            source_of,
        });
    }
    Ok(glows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::Transform;

    fn scene_glow(json: &str) -> CaptureModelGlow {
        serde_json::from_str(json).expect("glow parses")
    }

    fn prop(registry: &mut EntityRegistry) -> EntityId {
        let id = registry.spawn(Transform::default());
        registry
            .set_component(id, MeshComponent::stateless("models/prop.gltf".to_string()))
            .unwrap();
        id
    }

    fn strengths(props: &[EntityId], registry: &mut EntityRegistry, json: &str) -> Vec<f32> {
        let glows = resolve_capture_glows(registry, Some(&scene_glow(json)), &|_| None).unwrap();
        props
            .iter()
            .map(|&id| glows.body(id).expect("the prop glows").strength())
            .collect()
    }

    #[test]
    fn a_scene_glow_moves_with_its_time_loops_and_separates_two_props() {
        let mut registry = EntityRegistry::new();
        let props = [prop(&mut registry), prop(&mut registry)];
        let at = |registry: &mut EntityRegistry, ms: u32| {
            strengths(
                &props,
                registry,
                &format!(r#"{{ "strength": [0, 1, 0], "period_ms": 2000, "time_ms": {ms} }}"#),
            )
        };
        let start = at(&mut registry, 0);
        assert!((start[0] - start[1]).abs() > 1e-3, "in step: {start:?}");
        let later = at(&mut registry, 500);
        assert!((start[0] - later[0]).abs() > 1e-3, "{start:?} {later:?}");
        let looped = at(&mut registry, 2000);
        assert!((start[0] - looped[0]).abs() < 1e-3, "{start:?} {looped:?}");
    }

    #[test]
    fn no_scene_glow_leaves_props_undeclared() {
        let mut registry = EntityRegistry::new();
        let id = prop(&mut registry);
        let glows = resolve_capture_glows(&mut registry, None, &|_| None).unwrap();
        assert!(glows.body(id).is_none());
    }

    #[test]
    fn one_sample_holds_steady_and_bad_values_are_refused() {
        let steady = scene_glow(r#"{ "strength": [0.5] }"#);
        assert_eq!(steady.validate(), Ok(()));
        assert_eq!((steady.period_ms, steady.color), (1000.0, GLOW_WHITE));
        let mut registry = EntityRegistry::new();
        let props = [prop(&mut registry)];
        let shown = strengths(
            &props,
            &mut registry,
            r#"{ "strength": [0.5], "time_ms": 700 }"#,
        );
        assert_eq!(shown, [0.5]);

        for (json, expected) in [
            (r#"{ "strength": [] }"#, "at least one sample"),
            (r#"{ "strength": [-1] }"#, "strength samples"),
            (r#"{ "strength": [1], "period_ms": 0 }"#, "period_ms"),
            (r#"{ "strength": [1], "color": [1, 2, 0] }"#, "color"),
            (r#"{ "strength": [1], "time_ms": -1 }"#, "time_ms"),
        ] {
            let error = scene_glow(json).validate().expect_err(json);
            assert!(error.contains(expected), "{json}: {error}");
        }
    }
}
