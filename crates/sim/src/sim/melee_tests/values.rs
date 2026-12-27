// What a mode scales, and what a strike's own values override.

use super::*;
use postretro_foundation::defense::{DamageTypeDeclaration, DefenseVocabulary, PoolMultiplier};

/// `heavy` damage lands doubled, `shock` tripled.
fn vocabulary() -> Arc<DefenseVocabulary> {
    let scaled_by = |name: &str, scale| DamageTypeDeclaration {
        name: name.to_string(),
        matrix: [("health".to_string(), PoolMultiplier::Scale(scale))].into(),
    };
    Arc::new(DefenseVocabulary {
        layers: Vec::new(),
        damage_types: vec![scaled_by("heavy", 2.0), scaled_by("shock", 3.0)],
        default_damage_type: None,
        statuses: Vec::new(),
    })
}

fn damage_type(name: &str) -> Value {
    json!({ "kind": "damageType", "name": name })
}

/// One swing of a blade whose only strike is a rising with `own` on top, in a
/// mode with `mode`'s values: the damage at a body `ahead`.
fn hit(mode: Value, own: Value, ahead: f32) -> f32 {
    let merge = |mut base: Value, over: Value| {
        let base_fields = base.as_object_mut().unwrap();
        base_fields.extend(over.as_object().unwrap().clone());
        base
    };
    let mut host = Host::new(blade_with(|blade| {
        blade["primary"]["steps"] = json!([merge(rising(), own)]);
        blade["modes"] = json!([merge(json!({ "name": "only" }), mode)]);
        blade.as_object_mut().unwrap().remove("secondaryRoute");
    }));
    host.ctx
        .registry
        .borrow_mut()
        .set_defense_vocabulary(vocabulary());
    let body = host.body(ahead);
    host.tap(15, &[0]);
    host.damage(body)
}

#[test]
fn a_modes_range_scale_moves_an_inherited_reach_and_not_an_authored_one() {
    let scaled = json!({ "rangeScale": 0.5 });
    let authored = json!({ "reach": 2.2 });
    // The nearer body is inside either reach, the farther only the unscaled one.
    for (mode, own, ahead, hits) in [
        (json!({}), json!({}), 2.0, true),
        (scaled.clone(), json!({}), 2.0, false),
        (scaled.clone(), json!({}), 0.9, true),
        (scaled, authored, 2.0, true),
    ] {
        let damage = hit(mode.clone(), own.clone(), ahead);
        assert_eq!(damage > 0.0, hits, "{mode} {own} at {ahead}");
    }
}

#[test]
fn a_modes_damage_type_applies_where_the_strike_names_none() {
    let heavy = json!({ "damageType": damage_type("heavy") });
    let shock = json!({ "damageType": damage_type("shock") });
    for (mode, own, dealt) in [
        (json!({}), json!({}), 30.0),
        (heavy.clone(), json!({}), 60.0),
        (heavy, shock, 90.0),
    ] {
        let damage = hit(mode.clone(), own.clone(), 1.0);
        assert!((damage - dealt).abs() < 1e-3, "{mode} {own}: {damage}");
    }
}
