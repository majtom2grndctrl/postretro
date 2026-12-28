// `setEmitterRate` reaction primitive: scale the authored rates of every
// emitter matching the reaction's tag.
// See: context/lib/scripting.md §10.1 (Emitter and Particles)

use serde::{Deserialize, Serialize};

use postretro_entities::components::billboard_emitter::{
    BillboardEmitterComponent, clamp_rate_scale, is_rate_scale,
};
use postretro_entities::{EntityId, EntityRegistry};

use postretro_scripting_core::reaction_registry::ReactionError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SetEmitterRateArgs {
    pub(crate) scale: f32,
}

/// Write `args.scale` to every target's `BillboardEmitterComponent.rate_scale`.
///
/// Per-target behavior:
/// - Missing component → `log::warn!`, skip (tag matched a non-emitter — most
///   likely a tag typo).
/// - `scale` out of range → `log::warn!` once and clamp to the nearer end.
///   Continues for the remaining targets.
/// - Empty target set → no-op, debug log.
pub(crate) fn dispatch(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    args: &SetEmitterRateArgs,
) -> Result<(), ReactionError> {
    if targets.is_empty() {
        log::debug!("[Scripting] setEmitterRate: empty target set, no-op");
        return Ok(());
    }

    let rate_scale = clamp_rate_scale(args.scale);
    if !is_rate_scale(args.scale) {
        log::warn!(
            "[Scripting] setEmitterRate: scale {} is out of range; clamping to {rate_scale:?}",
            args.scale
        );
    }

    for &id in targets {
        let current = match registry.get_component::<BillboardEmitterComponent>(id) {
            Ok(c) => c.clone(),
            Err(_) => {
                log::warn!(
                    "[Scripting] setEmitterRate: entity {id} has no BillboardEmitterComponent; skipping"
                );
                continue;
            }
        };
        let mut next = current;
        next.rate_scale = rate_scale;
        if let Err(e) = registry.set_component(id, next) {
            log::warn!("[Scripting] setEmitterRate: failed to write component on {id}: {e:?}");
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::Transform;

    fn spawn_emitter(reg: &mut EntityRegistry, tags: &[&str]) -> EntityId {
        let id = reg.spawn(Transform::default());
        reg.set_component(id, BillboardEmitterComponent::new("ventSmoke"))
            .unwrap();
        if !tags.is_empty() {
            reg.set_tags(id, tags.iter().map(|t| t.to_string()).collect())
                .unwrap();
        }
        id
    }

    #[test]
    fn zeroes_the_scale_on_each_target() {
        let mut reg = EntityRegistry::new();
        let a = spawn_emitter(&mut reg, &["campfires"]);
        let b = spawn_emitter(&mut reg, &["campfires"]);
        dispatch(&mut reg, &[a, b], &SetEmitterRateArgs { scale: 0.0 }).unwrap();
        assert_eq!(
            reg.get_component::<BillboardEmitterComponent>(a)
                .unwrap()
                .rate_scale,
            0.0
        );
        assert_eq!(
            reg.get_component::<BillboardEmitterComponent>(b)
                .unwrap()
                .rate_scale,
            0.0
        );
    }

    #[test]
    fn updates_the_scale_to_a_positive_value() {
        let mut reg = EntityRegistry::new();
        let id = spawn_emitter(&mut reg, &[]);
        dispatch(&mut reg, &[id], &SetEmitterRateArgs { scale: 20.0 }).unwrap();
        let after = reg.get_component::<BillboardEmitterComponent>(id).unwrap();
        assert_eq!(after.rate_scale, 20.0);
    }

    #[test]
    fn a_scale_out_of_range_clamps_to_the_nearer_end() {
        for (scale, expected) in [
            (-7.5, 0.0),
            (f32::NAN, 0.0),
            (1.0e30, 1_000.0),
            (f32::INFINITY, 1_000.0),
        ] {
            let mut reg = EntityRegistry::new();
            let id = spawn_emitter(&mut reg, &[]);
            dispatch(&mut reg, &[id], &SetEmitterRateArgs { scale }).unwrap();
            let after = reg.get_component::<BillboardEmitterComponent>(id).unwrap();
            assert_eq!(after.rate_scale, expected, "{scale}");
        }
    }

    // A rate is a layer's to author, so a step that names one must not pass in
    // silence.
    #[test]
    fn args_need_a_scale() {
        let parse = |args| serde_json::from_value::<SetEmitterRateArgs>(args);
        assert_eq!(
            parse(serde_json::json!({ "scale": 0.5 })).unwrap(),
            SetEmitterRateArgs { scale: 0.5 }
        );
        let error = parse(serde_json::json!({ "rate": 5.0 })).unwrap_err();
        assert!(error.to_string().contains("`scale`"), "{error}");
    }

    #[test]
    fn empty_target_set_is_a_noop() {
        let mut reg = EntityRegistry::new();
        let id = spawn_emitter(&mut reg, &[]);
        dispatch(&mut reg, &[], &SetEmitterRateArgs { scale: 99.0 }).unwrap();
        let after = reg.get_component::<BillboardEmitterComponent>(id).unwrap();
        assert_eq!(after.rate_scale, 1.0);
    }

    #[test]
    fn non_emitter_target_is_skipped_with_warn() {
        let mut reg = EntityRegistry::new();
        // Entity with only a Transform — no emitter component.
        let bare = reg.spawn(Transform::default());
        let emitter = spawn_emitter(&mut reg, &[]);

        let captured = crate::scripting::reactions::log_capture::capture(|| {
            dispatch(
                &mut reg,
                &[bare, emitter],
                &SetEmitterRateArgs { scale: 0.0 },
            )
            .unwrap();
        });

        assert_eq!(
            reg.get_component::<BillboardEmitterComponent>(emitter)
                .unwrap()
                .rate_scale,
            0.0
        );
        assert!(
            captured.iter().any(|(lvl, msg)| *lvl == log::Level::Warn
                && msg.contains("no BillboardEmitterComponent")),
            "expected a warn-level log naming the missing component, got: {captured:?}"
        );
    }

    #[test]
    fn a_negative_scale_warns() {
        let mut reg = EntityRegistry::new();
        let id = spawn_emitter(&mut reg, &[]);
        let captured = crate::scripting::reactions::log_capture::capture(|| {
            dispatch(&mut reg, &[id], &SetEmitterRateArgs { scale: -1.0 }).unwrap();
        });
        assert!(
            captured
                .iter()
                .any(|(lvl, msg)| *lvl == log::Level::Warn && msg.contains("clamping to 0.0")),
            "expected a warn-level log about clamping, got: {captured:?}"
        );
    }
}
