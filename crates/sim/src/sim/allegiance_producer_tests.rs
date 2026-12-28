// The allegiance gate on the producers that stamp a hit before it lands:
// projectiles stamped at launch, statuses stamped by their applying hit, and
// the producers that name no attacker or name the victim itself.
// See: context/lib/entity_model.md §Components (Allegiance)

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::statuses::StatusApplier;
use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, EntityId, EntityRegistry, FactionRegistry,
    FriendlyFireDefaultsDescriptor, FriendlyFireDescriptor, FriendlyFireRowDescriptor,
    FriendlyFireShots, LiveFriendlyFire, PLAYER_FACTION_INDEX, ScriptCtx, Transform,
};
use postretro_foundation::{
    ImpactEventDescriptor, ProjectileBodyVisual, ProjectileDescriptor, ProjectileVisual,
    SplashDescriptor, SplashKnockbackDescriptor,
};
use serde_json::json;

use super::allegiance_tests::{
    DRONE_FACTION, HITSCAN_DAMAGE, ROCKET_DAMAGE, drone_row, drone_state, landed, set_faction,
    spawn_body, spawn_drone, spawn_squad_member, typed_registry, wall_behind_the_target,
};
use super::status_stage::run_status_stage;
use super::status_tick_tests::{BURNING, burning, declarations};
use crate::collision::CollisionWorld;
use crate::collision::MovingBody;
use crate::collision::moving::CombinedCollisionWorld;
use crate::impact_policy::ImpactPolicyRuntime;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::sim::allegiance::AllegianceStamp;
use crate::sim::projectile_stage::finish_spawn_tick;
use crate::sim::weapon_stage::{
    ProjectileSource, apply_authorized_weapon_impact_damage, spawn_projectile,
};
use crate::weapon::{ActivationOutcome, DamagePayload, ProjectileLaunch, WeaponImpact};

/// A burn's damage per tick, from `burning`.
const BURN_DAMAGE: f32 = 4.0;

/// Engine factions only, with the mod's default rows.
fn defaults(
    same: Option<FriendlyFireRowDescriptor>,
    cross: Option<FriendlyFireRowDescriptor>,
) -> FactionRegistry {
    FactionRegistry::default()
        .with_friendly_fire(
            Vec::<FriendlyFireDescriptor>::new(),
            &FriendlyFireDefaultsDescriptor {
                same_faction: same,
                cross_faction: cross,
            },
        )
        .expect("default rows are valid")
}

/// [`typed_registry`]'s vocabulary plus a refreshing, never-ending burn of 4
/// a tick; applications count on the current host tick.
fn install_burning(registry: &mut EntityRegistry) {
    let mut vocabulary = (**typed_registry().defense_vocabulary()).clone();
    vocabulary.statuses = declarations(burning("refresh", 100.0, None));
    registry.set_defense_vocabulary(Arc::new(vocabulary));
    registry.advance_host_tick();
    registry.set_status_applications_immediate(true);
}

/// Run the status stage for `periods` whole burn periods of host ticks;
/// returns how many ticks dispatched to impact policies.
fn burn_periods(registry: &mut EntityRegistry, factions: &FactionRegistry, periods: u32) -> usize {
    let tick_ticks = registry.defense_vocabulary().statuses[usize::from(BURNING)].tick_ticks;
    let mut drains = 0;
    for _ in 0..periods * tick_ticks {
        registry.advance_host_tick();
        run_status_stage(
            registry,
            LiveFriendlyFire::with_empty_overlay(factions),
            &mut |_| drains += 1,
        );
    }
    drains
}

fn health(registry: &EntityRegistry, entity: EntityId) -> f32 {
    registry
        .get_component::<HealthComponent>(entity)
        .expect("entity keeps its health")
        .current
}

/// `owner`'s rocket, launched through the production spawn at z = -3 down -Z
/// so one projectile stage strikes a body at z = -5: 30 direct, or with
/// `splash` a 4 m blast of a flat 30 that also lifts.
pub(super) fn launch_rocket(
    registry: &mut EntityRegistry,
    owner: EntityId,
    attackerless: bool,
    splash: bool,
) -> EntityId {
    let weapon = registry.spawn(Transform::default());
    let launch = ProjectileLaunch::for_test(
        Vec3::new(0.0, 0.0, -3.0),
        Vec3::NEG_Z,
        180.0,
        0.0,
        10.0,
        10.0,
        ROCKET_DAMAGE,
        Vec3::ZERO,
        "weapon.test.rocket".to_string(),
        ProjectileDescriptor {
            ghost: false,
            speed: 180.0,
            radius: 0.0,
            lifetime_ms: 10_000.0,
            visual: ProjectileVisual {
                body: ProjectileBodyVisual::Sprite {
                    sprite: "sprites/projectiles/test.png".to_string(),
                    size: 0.2,
                    opacity: 1.0,
                    rotation: 0.0,
                    tint: [1.0, 1.0, 1.0],
                    emissive: 0.0,
                    frame_duration_ms: None,
                },
                trail: None,
                light: None,
                impact_light: None,
            },
        },
        splash.then_some(SplashDescriptor {
            radius: 4.0,
            min_fraction: 1.0,
            self_damage: true,
            knockback: Some(SplashKnockbackDescriptor {
                speed: 6.0,
                upward_bias: 0.5,
                min_fraction: 1.0,
                self_scale: 1.0,
            }),
        }),
    );
    let source = ProjectileSource {
        attackerless,
        ..ProjectileSource::default()
    };
    let rocket =
        spawn_projectile(registry, owner, weapon, launch, None, source).expect("the rocket spawns");
    finish_spawn_tick(registry, [rocket]);
    rocket
}

/// One projectile stage against `world`.
pub(super) fn advance(
    registry: &Rc<RefCell<EntityRegistry>>,
    factions: &FactionRegistry,
    world: &CollisionWorld,
    on_impact: &mut impl FnMut(&mut EntityRegistry),
) {
    crate::sim::advance(
        registry,
        LiveFriendlyFire::with_empty_overlay(factions),
        &CombinedCollisionWorld::static_only(world, MovingBody::Nobody),
        &HitZoneStore::new(),
        0.0,
        1.0 / 60.0,
        on_impact,
    );
}

// A burn applied while its pair was hostile reads the row at each
// tick. Once the pair is protected its ticks deal nothing and run no policy,
// while the applier lives and after it leaves; the stamp outlives the applier.
#[test]
fn status_ticks_read_the_row_at_landing() {
    let hostile = drone_row(1.0, None, None);
    let protected = drone_row(0.0, None, None);
    let mut registry = EntityRegistry::new();
    install_burning(&mut registry);
    let shooter = spawn_squad_member(&mut registry);
    let drone = spawn_drone(&mut registry, Vec3::ZERO);
    let source = registry.intern_status_source("weapon.test.incendiary");
    let stamp = AllegianceStamp::current(&registry, shooter);
    registry.apply_status(
        drone,
        BURNING,
        StatusApplier::Entity(shooter),
        source,
        stamp,
    );

    assert_eq!(burn_periods(&mut registry, &hostile, 1), 1);
    assert_eq!(health(&registry, drone), 100.0 - BURN_DAMAGE);
    registry.take_impact_dispatches();

    let before = drone_state(&registry, drone);
    assert_eq!(
        burn_periods(&mut registry, &protected, 2),
        0,
        "applier live"
    );
    registry.despawn(shooter).expect("the applier leaves");
    assert_eq!(
        burn_periods(&mut registry, &protected, 2),
        0,
        "applier gone"
    );
    assert_eq!(drone_state(&registry, drone), before);
    assert!(registry.take_impact_dispatches().is_empty());

    assert_eq!(burn_periods(&mut registry, &hostile, 1), 1);
    assert_eq!(
        health(&registry, drone),
        100.0 - 2.0 * BURN_DAMAGE,
        "the burn keeps its applier's stamp after it left"
    );
}

// A rocket that lands after its player left applies a burn to a
// teammate through an impact policy. The burn carries the rocket's stamp, so
// under a same-faction row of 0.5 the blast and each burn tick deal half.
#[test]
fn orphaned_rocket_burn_carries_the_rocket_stamp() {
    let factions = defaults(Some(FriendlyFireRowDescriptor::damage(0.5)), None);
    let ctx = ScriptCtx::new();
    let (owner, teammate) = {
        let mut registry = ctx.registry.borrow_mut();
        install_burning(&mut registry);
        let owner = spawn_body(
            &mut registry,
            Vec3::new(0.0, 0.0, 10.0),
            Some(PLAYER_FACTION_INDEX),
        );
        let teammate = spawn_body(
            &mut registry,
            Vec3::new(0.0, 0.0, -5.0),
            Some(PLAYER_FACTION_INDEX),
        );
        launch_rocket(&mut registry, owner, false, true);
        registry.despawn(owner).expect("the player leaves");
        (owner, teammate)
    };
    let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
    runtime.replace_global_events(vec![ImpactEventDescriptor {
        id: "ignite".into(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: None,
        policy: vec![json!({
            "when": { "op": "not", "x": { "op": "input", "name": "@impact.status.burning" } },
            "do": [{
                "primitive": "applyStatus",
                "target": "@impact.target",
                "args": { "status": { "kind": "status", "name": "burning" } },
            }],
        })],
    }]);

    advance(
        &ctx.registry,
        &factions,
        &CollisionWorld::new(),
        &mut |registry| runtime.evaluate_pending_in_registry(registry),
    );

    let mut registry = ctx.registry.borrow_mut();
    assert_eq!(health(&registry, teammate), 100.0 - ROCKET_DAMAGE * 0.5);
    let burn = registry
        .statuses()
        .sets()
        .iter()
        .find(|set| set.entity == teammate)
        .and_then(|set| set.instances().next().copied())
        .expect("the blast's policy applied a burn");
    assert_eq!(
        burn.stamp,
        Some(AllegianceStamp {
            attacker: owner,
            faction: PLAYER_FACTION_INDEX,
        })
    );
    assert!(
        matches!(burn.applier, StatusApplier::Source(_)),
        "no damager"
    );
    burn_periods(&mut registry, &factions, 2);
    assert_eq!(
        health(&registry, teammate),
        100.0 - ROCKET_DAMAGE * 0.5 - 2.0 * BURN_DAMAGE * 0.5,
        "each tick deals half"
    );
}

// Two burns whose damagers both left share a credit source but carry
// different factions' stamps. Each keeps its own instance, so a teammate's
// burn ticks under the same-faction row of 0.5 and an enemy's in full; one
// refreshing the other would tick both under the first stamp's row.
#[test]
fn orphaned_burns_of_different_factions_keep_separate_instances() {
    let factions = defaults(Some(FriendlyFireRowDescriptor::damage(0.5)), None);
    let mut registry = EntityRegistry::new();
    install_burning(&mut registry);
    let player = spawn_body(&mut registry, Vec3::ZERO, Some(PLAYER_FACTION_INDEX));
    let teammate = spawn_body(
        &mut registry,
        Vec3::new(4.0, 0.0, 0.0),
        Some(PLAYER_FACTION_INDEX),
    );
    let enemy = spawn_body(
        &mut registry,
        Vec3::new(8.0, 0.0, 0.0),
        Some(DEFAULT_ENEMY_FACTION_INDEX),
    );
    let stamps = [teammate, enemy].map(|attacker| AllegianceStamp::current(&registry, attacker));
    for attacker in [teammate, enemy] {
        registry.despawn(attacker).expect("the damager leaves");
    }
    let source = registry.intern_status_source("weapon.test.incendiary");
    for stamp in stamps {
        registry.apply_status(
            player,
            BURNING,
            StatusApplier::Source(source),
            source,
            stamp,
        );
    }

    let burns: Vec<_> = registry
        .statuses()
        .sets()
        .iter()
        .filter(|set| set.entity == player)
        .flat_map(|set| set.instances().copied())
        .collect();
    assert_eq!(burns.len(), 2, "one instance per stamped faction");
    assert_eq!(
        burns.iter().map(|burn| burn.stamp).collect::<Vec<_>>(),
        stamps,
        "each instance keeps its own stamp"
    );

    assert_eq!(burn_periods(&mut registry, &factions, 2), 4);
    assert_eq!(
        health(&registry, player),
        100.0 - 2.0 * BURN_DAMAGE * 0.5 - 2.0 * BURN_DAMAGE,
        "each burn ticks on its own row"
    );
}

// Script damage, a trap's shot and a burn applied by a script name no
// attacker and read no row, even where every row lands nothing and the trap
// shares its victim's faction. Mover crush builds the same attackerless
// context and takes no friendly-fire table at all.
#[test]
fn attackerless_producers_skip_the_gate() {
    let nothing = || {
        Some(FriendlyFireRowDescriptor {
            damage: 0.0,
            knockback: None,
            dispatch: None,
            shots: Some(FriendlyFireShots::Stop),
        })
    };
    let factions = defaults(nothing(), nothing());
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (drone, player) = {
        let mut registry = registry.borrow_mut();
        install_burning(&mut registry);
        let drone = spawn_body(
            &mut registry,
            Vec3::new(0.0, 0.0, -5.0),
            Some(DRONE_FACTION),
        );
        let player = spawn_body(
            &mut registry,
            Vec3::new(20.0, 0.0, 0.0),
            Some(PLAYER_FACTION_INDEX),
        );
        crate::health::reactions::dispatch(
            &mut registry,
            &[drone, player],
            &crate::health::reactions::ApplyDamageArgs {
                amount: HITSCAN_DAMAGE,
                damage_type: None,
            },
        )
        .expect("script damage dispatches");
        let source = registry.intern_status_source("script.applyStatus");
        for body in [drone, player] {
            registry.apply_status(body, BURNING, StatusApplier::Source(source), source, None);
        }
        let trap = registry.spawn(Transform::default());
        set_faction(&mut registry, trap, DRONE_FACTION);
        launch_rocket(&mut registry, trap, true, false);
        (drone, player)
    };

    advance(&registry, &factions, &CollisionWorld::new(), &mut |_| {});
    let mut registry = registry.borrow_mut();
    assert_eq!(
        health(&registry, drone),
        100.0 - HITSCAN_DAMAGE - ROCKET_DAMAGE,
        "script damage and the trap's shot land in full"
    );
    assert_eq!(health(&registry, player), 100.0 - HITSCAN_DAMAGE);
    burn_periods(&mut registry, &factions, 1);
    for body in [drone, player] {
        let expected = if body == drone {
            100.0 - HITSCAN_DAMAGE - ROCKET_DAMAGE - BURN_DAMAGE
        } else {
            100.0 - HITSCAN_DAMAGE - BURN_DAMAGE
        };
        assert_eq!(
            health(&registry, body),
            expected,
            "a scripted burn lands in full"
        );
    }
}

// Under the engine's defaults and under mod defaults that land nothing,
// an unaligned prop takes a player's hitscan, a player's rocket and a
// monster's rocket in full; a rocket whose owner is unaligned lands in full
// on a drone and on a player.
#[test]
fn unaligned_victim_and_attacker_take_full_hits() {
    let nothing = || Some(FriendlyFireRowDescriptor::damage(0.0));
    for factions in [
        defaults(None, None),
        defaults(nothing(), None),
        defaults(None, nothing()),
    ] {
        let registry = Rc::new(RefCell::new(EntityRegistry::new()));
        let prop = {
            let mut registry = registry.borrow_mut();
            let player = spawn_body(
                &mut registry,
                Vec3::new(20.0, 0.0, 0.0),
                Some(PLAYER_FACTION_INDEX),
            );
            let prop = spawn_body(&mut registry, Vec3::new(0.0, 0.0, -5.0), None);
            let weapon = registry.spawn(Transform::default());
            let impact = WeaponImpact {
                point: Vec3::new(0.0, 0.0, -4.5),
                normal: Vec3::Z,
                direction: Vec3::ZERO,
                target: Some(prop),
                zone: None,
                outcome: ActivationOutcome::Hit(DamagePayload {
                    amount: HITSCAN_DAMAGE,
                    impulse: Vec3::ZERO,
                    damage_type: None,
                }),
            };
            assert!(apply_authorized_weapon_impact_damage(
                &mut registry,
                LiveFriendlyFire::with_empty_overlay(&factions),
                weapon,
                Some(player),
                &impact,
                "weapon.test.pistol".to_string(),
                HITSCAN_DAMAGE,
            ));
            launch_rocket(&mut registry, player, false, false);
            prop
        };
        advance(&registry, &factions, &CollisionWorld::new(), &mut |_| {});
        {
            let mut registry = registry.borrow_mut();
            let monster = spawn_body(
                &mut registry,
                Vec3::new(20.0, 0.0, 0.0),
                Some(DEFAULT_ENEMY_FACTION_INDEX),
            );
            launch_rocket(&mut registry, monster, false, false);
        }
        advance(&registry, &factions, &CollisionWorld::new(), &mut |_| {});
        assert_eq!(
            health(&registry.borrow(), prop),
            100.0 - HITSCAN_DAMAGE - 2.0 * ROCKET_DAMAGE,
            "the prop takes each hit in full"
        );
        registry.borrow_mut().despawn(prop).unwrap();

        for victim_faction in [DRONE_FACTION, PLAYER_FACTION_INDEX] {
            let victim = {
                let mut registry = registry.borrow_mut();
                let victim = spawn_body(
                    &mut registry,
                    Vec3::new(0.0, 0.0, -5.0),
                    Some(victim_faction),
                );
                let breakable = spawn_body(&mut registry, Vec3::new(20.0, 0.0, 0.0), None);
                launch_rocket(&mut registry, breakable, false, false);
                victim
            };
            advance(&registry, &factions, &CollisionWorld::new(), &mut |_| {});
            let mut registry = registry.borrow_mut();
            assert_eq!(
                health(&registry, victim),
                100.0 - ROCKET_DAMAGE,
                "an unaligned owner's rocket lands in full on faction {victim_faction}"
            );
            registry.despawn(victim).unwrap();
        }
    }
}

// Your own rocket damages and lifts you under `selfDamage` while the
// player → player row lands nothing on the teammate beside you; your own
// burn ticks on you in full.
#[test]
fn self_hits_bypass_the_row() {
    let factions = defaults(Some(FriendlyFireRowDescriptor::damage(0.0)), None);
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (shooter, teammate) = {
        let mut registry = registry.borrow_mut();
        install_burning(&mut registry);
        let shooter = spawn_body(
            &mut registry,
            Vec3::new(0.0, 0.0, -5.0),
            Some(PLAYER_FACTION_INDEX),
        );
        let teammate = spawn_body(
            &mut registry,
            Vec3::new(1.5, 0.0, -5.0),
            Some(PLAYER_FACTION_INDEX),
        );
        launch_rocket(&mut registry, shooter, false, true);
        (shooter, teammate)
    };

    advance(&registry, &factions, &wall_behind_the_target(), &mut |_| {});

    let mut registry = registry.borrow_mut();
    let own = landed(&registry, shooter);
    assert_eq!(own.health, 100.0 - ROCKET_DAMAGE, "your rocket hurts you");
    assert!(own.velocity.y > 0.0, "and lifts you");
    let beside = landed(&registry, teammate);
    assert_eq!((beside.health, beside.velocity), (100.0, Vec3::ZERO));

    let source = registry.intern_status_source("weapon.test.incendiary");
    let stamp = AllegianceStamp::current(&registry, shooter);
    registry.apply_status(
        shooter,
        BURNING,
        StatusApplier::Entity(shooter),
        source,
        stamp,
    );
    burn_periods(&mut registry, &factions, 1);
    assert_eq!(
        health(&registry, shooter),
        100.0 - ROCKET_DAMAGE - BURN_DAMAGE,
        "your own burn ticks in full"
    );
}
