// The authored dev policies through the authoritative spawn, impact and shot paths.
// See: context/lib/scripting.md §12 (NPC life states).

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::{cell::RefCell, rc::Rc};

use glam::Vec3;
use postretro_entities::components::{
    ammo_reserve::AmmoReserve,
    defense_layers::DefenseLayersComponent,
    deferred_effect::DeferredEffectComponent,
    health::{DamageContext, DamageProducer, HealthComponent, apply_damage_with_context},
    inventory::Inventory,
    map_ordinal::MapOrdinal,
    weapon::WeaponComponent,
};
use postretro_entities::{
    ComponentKind, EntityId, NamedReaction, NpcEventDescriptor, NpcEventSource,
    PrimitiveDescriptor, ReactionDescriptor, ScriptCtx, SlotValue, Transform,
};
use postretro_foundation::{DamagePayload, Seat};
use postretro_scripting_core::defense_vocabulary::commit_defense_vocabulary;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
use postretro_scripting_core::reaction_registry::{
    ReactionPrimitiveRegistry, SystemReactionRegistry,
};
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_test_log_capture::LogCapture;

use super::{run_death_sweep_with_progress, weapon_stage::run_local_weapon_command};
use crate::collision::CollisionWorld;
use crate::impact_effects::{run_end_of_frame_removal_pass, tick_deferred_effects};
use crate::impact_policy::ImpactPolicyRuntime;
use crate::scripting::{
    builtins::apply_data_archetype_dispatch, map_entity::MapEntity, primitives::register_all,
};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::weapon::{FireButtonState, WeaponFireCommand};

const DT: f32 = 1.0 / 60.0;
const RECOVERY_TICKS: usize = 3 * 60;
const XP: &str = "progression.xp";

struct DevCombat {
    ctx: ScriptCtx,
    impacts: ImpactPolicyRuntime,
    progress: ProgressTracker,
}

impl DevCombat {
    fn install() -> Self {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
        let mod_root = tempfile::tempdir().unwrap();
        let compiled = postretro_script_compiler::bundle_entry(&content.join("start-script.ts"))
            .expect("the dev mod bundles");
        fs::write(mod_root.path().join("start-script.js"), compiled).unwrap();
        fs::copy(
            content.join("identity.json"),
            mod_root.path().join("identity.json"),
        )
        .unwrap();

        let ctx = ScriptCtx::new();
        let mut primitives = PrimitiveRegistry::new();
        register_all(&mut primitives, ctx.clone());
        let mut runtime =
            ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx).unwrap();
        runtime.run_mod_init(mod_root.path()).unwrap();
        let mut manifest = runtime.mod_manifest().unwrap().clone();
        manifest.resolve_entity_faction_indices().unwrap();
        commit_defense_vocabulary(&ctx, manifest.defense);
        {
            let mut data = ctx.data_registry.borrow_mut();
            data.default_npc_life_states = manifest.default_npc_life_states;
            data.replace_entity_types(manifest.entities);
            ctx.registry
                .borrow_mut()
                .set_default_npc_life_states(data.default_npc_life_states.clone());
        }
        let mut impacts = ImpactPolicyRuntime::new(ctx.clone());
        impacts.replace_global_events(manifest.events);
        Self {
            ctx,
            impacts,
            progress: ProgressTracker::new(),
        }
    }

    fn place(&self, classname: &str, tags: &[&str]) -> EntityId {
        let mut registry = self.ctx.registry.borrow_mut();
        let ordinal = registry.iter_with_kind(ComponentKind::Brain).count() as u32;
        let placement = MapEntity {
            map_ordinal: Some(ordinal),
            classname: classname.into(),
            origin: Vec3::new(0.0, 0.0, -2.0),
            angles: Vec3::ZERO,
            key_values: Default::default(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
        };
        let handled = apply_data_archetype_dispatch(
            &[placement],
            &self.ctx.data_registry.borrow().entities,
            &HashSet::new(),
            &mut registry,
            None,
        );
        assert!(handled.contains(classname), "dev descriptor {classname}");
        registry
            .iter_with_kind(ComponentKind::Brain)
            .find(|&(id, _)| {
                registry
                    .get_component::<MapOrdinal>(id)
                    .is_ok_and(|placed| placed.0 == ordinal)
            })
            .expect("descriptor spawned a brain")
            .0
    }

    fn player(&self, seat: Seat) -> EntityId {
        let mut registry = self.ctx.registry.borrow_mut();
        let pawn = registry.spawn(Transform::default());
        registry
            .set_component(pawn, crate::trigger_bindings::group_tick_tests::movement())
            .unwrap();
        registry.set_component(pawn, AmmoReserve::new()).unwrap();
        registry.bind_pawn_seat(pawn, seat);
        pawn
    }

    fn xp(&self, seat: Seat) -> f32 {
        let slots = self.ctx.slot_table.borrow();
        match slots.get(XP).and_then(|slot| slot.per_seat_value(seat)) {
            Some(SlotValue::Number(value)) => *value,
            other => panic!("expected {XP} for {seat:?}, got {other:?}"),
        }
    }

    fn hit(&mut self, target: EntityId, attacker: EntityId, amount: f32) {
        let mut registry = self.ctx.registry.borrow_mut();
        let mut context = DamageContext::new("dev-lifecycle-fixture", DamageProducer::InTick);
        context.attacker = Some(attacker);
        assert!(apply_damage_with_context(
            &mut registry,
            target,
            &DamagePayload {
                amount,
                impulse: Vec3::ZERO,
                damage_type: None,
            },
            context,
        ));
        self.impacts.evaluate_pending_in_registry(&mut registry);
    }

    fn sweep(&mut self) {
        run_death_sweep_with_progress(&self.ctx.registry, &mut self.progress, None);
    }

    fn deferred_tick(&mut self) {
        tick_deferred_effects(&mut self.ctx.registry.borrow_mut(), DT);
        self.sweep();
    }

    fn check(&self, target: EntityId, state: &str, hp: f32) {
        let data = self.ctx.data_registry.borrow();
        let state = data
            .life_state_names
            .iter()
            .position(|name| name == state)
            .unwrap() as u8;
        let registry = self.ctx.registry.borrow();
        assert_eq!(registry.npc_life_state_id(target), Some(state));
        assert_eq!(
            registry
                .get_component::<HealthComponent>(target)
                .unwrap()
                .current,
            hp
        );
    }

    fn entries(&self) -> Vec<String> {
        self.ctx
            .registry
            .borrow_mut()
            .take_npc_life_state_entries()
            .into_iter()
            .map(|entry| entry.state)
            .collect()
    }
}

fn assert_lifecycle_warnings_absent(log: &LogCapture) {
    for record in log.records() {
        assert!(
            !record.message.contains("cannot revive")
                && !record.message.contains("without a corpse life state"),
            "{}",
            record.message,
        );
    }
}

fn trace_zombie_entries(ctx: &ScriptCtx) -> (SystemReactionRegistry, Rc<RefCell<Vec<String>>>) {
    let states = ["down", "dead", "alive"];
    let mut data = ctx.data_registry.borrow_mut();
    data.set_level_reactions(
        states
            .map(|state| NamedReaction {
                name: state.into(),
                unnamed: false,
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: "observe_entry".into(),
                    target: None,
                    kind: None,
                    tag: None,
                    on_complete: None,
                    args: serde_json::json!({ "state": state }),
                }),
            })
            .into(),
    );
    data.level_npc_events = states
        .map(|state| NpcEventDescriptor {
            tag: Some("combat-zombie".into()),
            source: NpcEventSource::EntersLifeState {
                state: state.into(),
            },
            fire: vec![state.into()],
        })
        .into();
    data.recompose(&[]);

    let trace = Rc::new(RefCell::new(Vec::new()));
    let observe = trace.clone();
    let mut systems = SystemReactionRegistry::new();
    systems.register("observe_entry", move |args, _queue| {
        observe
            .borrow_mut()
            .push(args["state"].as_str().unwrap().into());
        Ok(())
    });
    (systems, trace)
}

#[test]
fn dev_combat_dummy_and_zombie_recover_at_three_seconds() {
    let log = LogCapture::start();
    let mut combat = DevCombat::install();
    // These are the two revivable placements in combat-demo.map. The source
    // placement guard checks their tags against every dev map.
    let dummy = combat.place("target_dummy", &["dummy"]);
    let zombie = combat.place("reference_enemy", &["enemy", "combat-zombie"]);
    let shooter = combat.player(Seat(0));
    combat.check(dummy, "alive", 48.0);
    combat.check(zombie, "alive", 70.0);
    assert!(combat.entries().is_empty());

    combat.hit(dummy, shooter, 48.0);
    combat.hit(zombie, shooter, 1_000.0);
    combat.sweep();
    for _ in 1..RECOVERY_TICKS {
        combat.deferred_tick();
    }
    combat.check(dummy, "down", 0.0);
    combat.check(zombie, "down", 0.0);
    assert_eq!(combat.entries(), ["down", "down"]);
    assert_eq!(combat.ctx.registry.borrow().counted_corpse_count(), 0);

    combat.deferred_tick();
    combat.check(dummy, "alive", 48.0);
    combat.check(zombie, "alive", 70.0);
    assert_eq!(combat.entries(), ["alive", "alive"]);
    assert_lifecycle_warnings_absent(&log);
}

#[test]
fn dev_enemy_rewards_belong_to_the_downer_or_finisher() {
    let log = LogCapture::start();
    let mut combat = DevCombat::install();
    let zombie = combat.place("reference_enemy", &["enemy", "combat-zombie"]);
    let enemy = combat.place("reference_enemy", &["enemy"]);
    let downer = combat.player(Seat(0));
    let finisher = combat.player(Seat(1));

    // The first hit overkills, but its original target state is still alive.
    combat.hit(zombie, downer, 1_000.0);
    combat.sweep();
    combat.check(zombie, "down", 0.0);
    assert_eq!([combat.xp(Seat(0)), combat.xp(Seat(1))], [5.0, 0.0]);
    assert!(!combat.ctx.registry.borrow().is_leaving_frame(zombie));

    combat.hit(zombie, finisher, 3.0);
    combat.check(zombie, "dead", 0.0);
    assert_eq!([combat.xp(Seat(0)), combat.xp(Seat(1))], [5.0, 15.0]);
    assert!(combat.ctx.registry.borrow().is_leaving_frame(zombie));
    combat
        .ctx
        .registry
        .borrow_mut()
        .remove_component::<DefenseLayersComponent>(enemy)
        .unwrap();
    combat.hit(enemy, downer, 70.0);
    combat.check(enemy, "dead", 0.0);
    assert_eq!(combat.xp(Seat(0)), 15.0);
    assert!(!combat.ctx.registry.borrow().is_leaving_frame(enemy));
    combat.hit(enemy, finisher, 1.0);
    combat.hit(enemy, finisher, 3.0);
    assert_eq!(
        combat.xp(Seat(1)),
        15.0,
        "a second hit and a gib pay no extra XP"
    );
    assert!(combat.ctx.registry.borrow().is_leaving_frame(enemy));

    combat.sweep();
    let mut removed = Vec::new();
    run_end_of_frame_removal_pass(&mut combat.ctx.registry.borrow_mut(), |report| {
        assert!(report.is_kill());
        removed.push(report.entity);
    });
    assert_eq!(removed, [zombie, enemy]);
    assert_lifecycle_warnings_absent(&log);
}

#[test]
fn dev_shotgun_downs_and_finishes_the_zombie_in_one_shell() {
    let log = LogCapture::start();
    let mut combat = DevCombat::install();
    let (systems, entry_trace) = trace_zombie_entries(&combat.ctx);
    let sequence = SequencedPrimitiveRegistry::new();
    let reactions = ReactionPrimitiveRegistry::new();
    let zombie = combat.place("reference_enemy", &["enemy", "combat-zombie"]);
    let shooter = combat.player(Seat(0));
    let (shotgun, aim_origin) = {
        let data = combat.ctx.data_registry.borrow();
        let descriptor = data
            .entities
            .iter()
            .find(|desc| desc.canonical_name.as_deref() == Some("reference_shotgun"))
            .unwrap();
        let mut registry = combat.ctx.registry.borrow_mut();
        let shotgun = registry.spawn(Transform::default());
        registry
            .set_component(
                shotgun,
                WeaponComponent::from_descriptor_with_canonical(
                    descriptor.weapon.as_ref().unwrap(),
                    descriptor.canonical_name.as_deref(),
                ),
            )
            .unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(shotgun);
        registry.set_component(shooter, inventory).unwrap();

        // Set up a wounded, unarmored target. The authored 3-HP pellet first
        // crosses 2 HP to zero, then the next pellet can overkill at -3.
        registry
            .remove_component::<DefenseLayersComponent>(zombie)
            .unwrap();
        let mut health = registry
            .get_component::<HealthComponent>(zombie)
            .unwrap()
            .clone();
        health.current = 2.0;
        let offset = health.hitbox.as_ref().unwrap().offset;
        registry.set_component(zombie, health).unwrap();
        let target = registry
            .get_component::<Transform>(zombie)
            .unwrap()
            .position
            + offset;
        (shotgun, target + Vec3::Z)
    };

    let mut contact_rewards = Vec::new();
    let tick = run_local_weapon_command(
        &combat.ctx.registry,
        Some(shooter),
        false,
        None,
        &WeaponFireCommand {
            button: FireButtonState {
                pressed: true,
                active: true,
            },
            aim_origin,
            aim_direction: Vec3::NEG_Z,
            can_fire: true,
        },
        false,
        &CollisionWorld::new(),
        &HitZoneStore::new(),
        0.0,
        DT,
        &mut |registry| {
            combat.impacts.evaluate_pending_in_registry(registry);
            contact_rewards.push(
                combat
                    .ctx
                    .slot_table
                    .borrow()
                    .get(XP)
                    .unwrap()
                    .per_seat_value(Seat(0))
                    .cloned(),
            );
        },
    );
    assert_eq!(tick.weapon_impact_points.len(), 8);
    assert_eq!(
        contact_rewards,
        [Some(SlotValue::Number(5.0)), Some(SlotValue::Number(20.0))]
    );
    crate::npc_lifecycle::dispatch_entries(&combat.ctx, &sequence, &reactions, &systems);
    assert_eq!(entry_trace.borrow().as_slice(), ["down", "dead"]);
    assert!(
        combat
            .ctx
            .registry
            .borrow()
            .get_component::<DeferredEffectComponent>(zombie)
            .unwrap()
            .pending
            .is_empty()
    );
    assert_eq!(
        combat
            .ctx
            .registry
            .borrow()
            .get_component::<WeaponComponent>(shotgun)
            .unwrap()
            .magazine,
        7,
        "both awards came from one shell",
    );

    // Leave the marked entity in the registry while the recovery delay elapses,
    // so this checks cancellation before frame-end destruction can hide it.
    for _ in 0..RECOVERY_TICKS {
        combat.deferred_tick();
    }
    combat.check(zombie, "dead", 0.0);
    crate::npc_lifecycle::dispatch_entries(&combat.ctx, &sequence, &reactions, &systems);
    assert_eq!(entry_trace.borrow().as_slice(), ["down", "dead"]);
    run_end_of_frame_removal_pass(&mut combat.ctx.registry.borrow_mut(), |report| {
        assert_eq!(report.entity, zombie);
        assert!(report.is_kill());
    });
    assert!(!combat.ctx.registry.borrow().exists(zombie));
    assert_lifecycle_warnings_absent(&log);
}
