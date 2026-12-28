// Tests: a client's own glow survives joining a host whose glow differs.
// See: context/lib/networking.md

use super::*;
use postretro_foundation::{
    AttackModeDescriptor, FalloffKind, GLOW_WHITE, GlowDescriptor, GlowLevel, HeatResource,
    PresentationEasing, ProjectileBodyVisual, ProjectileDescriptor, ProjectileLight,
    ProjectileVisual, UnchargedGlow, VisualHeat,
};

fn level(strength: f32) -> GlowLevel {
    GlowLevel {
        strength,
        color: GLOW_WHITE,
    }
}

fn steady(strength: f32) -> GlowDescriptor {
    GlowDescriptor::Steady(level(strength))
}

fn projectile(glow: Option<GlowDescriptor>) -> ProjectileDescriptor {
    ProjectileDescriptor {
        speed: 30.0,
        radius: 0.1,
        lifetime_ms: 2_000.0,
        visual: ProjectileVisual {
            light: Some(ProjectileLight {
                color: [1.0, 0.5, 0.2],
                intensity: 2.0,
                falloff_range: 6.0,
                falloff_model: FalloffKind::Linear,
                follow_glow: glow.is_some(),
            }),
            body: ProjectileBodyVisual::Model {
                model: "models/rocket.glb".to_string(),
                glow,
            },
            trail: None,
            impact_light: None,
        },
        ghost: false,
    }
}

/// A launcher with one projectile mode, glowing at `strength` throughout.
pub(super) fn launcher(strength: Option<f32>) -> WeaponDescriptor {
    let glow = strength.map(steady);
    let mut weapon = weapon_descriptor("launcher").weapon.unwrap();
    weapon.resolution = ResolutionMode::Projectile;
    weapon.projectile = Some(projectile(glow.clone()));
    let mut mode: AttackModeDescriptor =
        serde_json::from_value(serde_json::json!({ "name": "shell" })).unwrap();
    mode.projectile = Some(projectile(glow.clone()));
    weapon.modes = vec![mode];
    weapon.glow = glow.map(|glow| UnchargedGlow::Plain(glow).into());
    weapon
}

/// The row a host carrying `weapon` sends.
pub(super) fn row_from(weapon: &WeaponDescriptor) -> WieldableTuningPayload {
    let mut payload = tuning_for_slot(
        0,
        "launcher",
        weapon.range,
        100.0,
        weapon.lower_ms,
        weapon.raise_ms,
    );
    let row = payload.wieldables[0].as_mut().unwrap();
    row.primary = weapon.primary.clone();
    row.resolution = weapon.resolution;
    row.projectile = weapon.projectile.clone();
    row.resource = weapon.resource.clone();
    row.modes = weapon.modes.clone();
    row.mode_numbers = vec![0; weapon.modes.len()];
    let [row, ..] = TuningPayload::new(None, payload.wieldables, test_environment()).wieldables;
    row.unwrap()
}

/// This client's launcher after the host's `row` lands on it.
fn joined(local: &WeaponDescriptor, row: &WieldableTuningPayload) -> WeaponComponent {
    joined_by(local, &[row])
}

/// [`joined`], for `rows` landing in turn.
pub(super) fn joined_by(
    local: &WeaponDescriptor,
    rows: &[&WieldableTuningPayload],
) -> WeaponComponent {
    let mut own = weapon_descriptor("launcher");
    own.weapon = Some(local.clone());
    let mut registry = EntityRegistry::new();
    let id = registry.spawn(Transform::default());
    registry
        .set_component(id, WeaponComponent::from_descriptor(local))
        .unwrap();
    for row in rows {
        assert!(
            apply_net_wieldable_tuning(std::slice::from_ref(&own), &mut registry, id, row),
            "the row applies"
        );
    }
    registry
        .get_component::<WeaponComponent>(id)
        .unwrap()
        .clone()
}

fn assert_glows(weapon: &WeaponComponent, expected: Option<f32>) {
    let glow = expected.map(steady);
    assert_eq!(weapon.projectile, Some(projectile(glow.clone())));
    assert_eq!(weapon.attack_modes[0].projectile, Some(projectile(glow)));
}

#[test]
fn a_clients_glow_survives_a_host_that_glows_otherwise() {
    for (local, host) in [
        (Some(2.0), None),
        (Some(2.0), Some(5.0)),
        (Some(0.0), None),
        (None, Some(5.0)),
    ] {
        let local_weapon = launcher(local);
        // Alike but for glow: nothing to install.
        let same = row_from(&launcher(host));
        assert!(net_wieldable_gameplay_matches(
            &WeaponComponent::from_descriptor(&local_weapon),
            &same
        ));
        assert_glows(&joined(&local_weapon, &same), local);

        // Tuned otherwise: the row installs around this client's glow.
        let mut tuned = launcher(host);
        tuned.range = 99.0;
        tuned.projectile.as_mut().unwrap().speed = 45.0;
        let weapon = joined(&local_weapon, &row_from(&tuned));
        assert_eq!(weapon.range, 99.0);
        let mut expected = projectile(local.map(steady));
        expected.speed = 45.0;
        assert_eq!(weapon.projectile, Some(expected));
        assert_eq!(
            weapon.attack_modes[0].projectile,
            Some(projectile(local.map(steady)))
        );
    }
}

// Regression: the glow was kept from the installed instance, so a host row that
// dropped what holds it, then one that restored it, lost it for good.
#[test]
fn a_clients_glow_returns_when_the_host_restores_what_holds_it() {
    let local = launcher(Some(2.0));
    let whole = row_from(&launcher(None));
    let each_projectile = |weapon: &mut WeaponDescriptor, edit: fn(&mut ProjectileDescriptor)| {
        edit(weapon.projectile.as_mut().unwrap());
        edit(weapon.modes[0].projectile.as_mut().unwrap());
    };
    type Edit<'a> = &'a dyn Fn(&mut WeaponDescriptor);
    let drops: [(&str, Edit); 4] = [
        ("projectile", &|weapon| {
            weapon.resolution = ResolutionMode::Hitscan;
            weapon.projectile = None;
        }),
        ("light", &|weapon| {
            each_projectile(weapon, |projectile| projectile.visual.light = None);
        }),
        ("body", &|weapon| {
            each_projectile(weapon, |projectile| {
                projectile.visual.body = serde_json::from_value(
                    serde_json::json!({ "kind": "sprite", "sprite": "sprites/shell.png" }),
                )
                .unwrap();
            });
        }),
        ("mode", &|weapon| weapon.modes.clear()),
    ];
    for (dropped, drop) in drops {
        let mut host = launcher(None);
        drop(&mut host);
        let without = row_from(&host);
        assert!(
            !net_wieldable_gameplay_matches(&joined(&local, &without), &whole),
            "{dropped}: the row drops it"
        );
        assert_glows(&joined_by(&local, &[&whole, &without, &whole]), Some(2.0));
    }
}

// The host need not declare the resource this client's glow follows; losing
// the whole row over it would leave the client predicting its own tuning.
#[test]
fn a_state_driven_glow_never_costs_a_client_the_hosts_row() {
    let mut local = weapon_descriptor("blaster").weapon.unwrap();
    local.resource = Some(WeaponResource::Heat(HeatResource {
        heat_per_shot: 10.0,
        overheat_at: 100.0,
        cool_per_second: 20.0,
        cool_delay_ms: 0.0,
        overheat_behavior: Default::default(),
    }));
    local.glow = Some(
        UnchargedGlow::ByHeat {
            cold: level(0.1),
            hot: level(2.0),
            overheated: None,
        }
        .into(),
    );
    let mut host = local.clone();
    host.resource = None;
    host.glow = None;
    host.range = 99.0;
    let weapon = joined(&local.clone().validate().unwrap(), &row_from(&host));
    assert!(weapon.heat.is_none() && weapon.range == 99.0);

    // Nor does the resource that visual heat stands in for.
    let resource = local.resource.take();
    local.glow = Some(
        UnchargedGlow::ByVisualHeat {
            cold: level(0.1),
            hot: level(2.0),
            visual_heat: VisualHeat {
                heat_per_shot: 10.0,
                hot_at: 100.0,
                cool_per_second: 20.0,
                cool_delay_ms: 0.0,
                easing: PresentationEasing::EaseOut,
            },
        }
        .into(),
    );
    host.resource = resource;
    let weapon = joined(&local.validate().unwrap(), &row_from(&host));
    assert!(weapon.heat.is_some() && weapon.range == 99.0);
}

#[test]
fn a_remote_mesh_glows_by_this_clients_own_descriptor() {
    let mut descriptor = enemy_mesh_descriptor("drone", true);
    let mesh = descriptor.mesh.as_mut().unwrap();
    mesh.glow = Some(steady(0.0));
    mesh.animations.get_mut("attack").unwrap().glow = Some(steady(3.0));
    let mut registry = EntityRegistry::new();
    let id = spawn_transform_only(&mut registry);
    assert!(materialize_net_mesh_presentation(
        "drone",
        &[descriptor],
        &mut registry,
        id,
        None
    ));
    let mesh = registry.get_component::<MeshComponent>(id).unwrap();
    assert_eq!(mesh.glow, Some(steady(0.0)));
    let states = &mesh.animation.as_ref().unwrap().states;
    assert_eq!(states["attack"].glow, Some(steady(3.0)));
    assert_eq!(states["idle"].glow, None);
}
