//! Authored recovery before the NPC death sweep (E10 acceptance 19).
//! See: context/lib/scripting.md §12 (NPC life states).

use std::path::Path;

use postretro_entities::{
    ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_foundation::SplashDescriptor;
use postretro_level_format::data_script::DataScriptSection;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::reaction_registry::{
    ReactionPrimitiveRegistry, SystemReactionRegistry,
};
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;

use super::*;
use crate::collision::MovingBody;
use crate::collision::{CollisionWorld, moving::CombinedCollisionWorld};
use crate::health::reactions::{self, ApplyDamageArgs};
use crate::scripting_systems::system_reactions::{
    SystemReactionIrBindings, SystemStateSink, register_system_reaction_primitives,
};
use crate::sim::{apply_authorized_weapon_impact_damage, run_death_sweep_with_progress};
use crate::weapon::{ActivationOutcome, WeaponImpact};

const SCRIPT: &str = r#"
local Postretro = require("postretro")
local waves = Postretro.defineStore("waves", {
  kills = { type = "number", default = 0, network = "shared" },
  killsSeenOnRecovery = { type = "number", default = 0, network = "shared" },
})
local wave = Postretro.npcs({ tag = "wave" })
local count = Postretro.defineReaction("waves.count",
  Postretro.updateState(waves.kills, Postretro.read(waves.kills):plus(1)))
local recover = Postretro.defineReaction("waves.recover",
  Postretro.updateState(waves.killsSeenOnRecovery,
    Postretro.read(waves.killsSeenOnRecovery):plus(Postretro.read(waves.kills))))

local function killingHit(target)
  local aboveZero = target.healthBefore:gt(0)
  return aboveZero["and"](aboveZero, target.healthAfter:le(0))
end

local cancelDeath = Postretro.defineImpactEvent("cancel-death", { tag = "cancel" }, function(impact)
  local target = impact.target
  return {
    { when = target:inLifeState("alive"), ["do"] = { target:setLifeState("dead") } },
    { when = target:inLifeState("dead"), ["do"] = {
      target:setLifeState("alive"), target:setHealth(target.maxHealth),
    } },
  }
end)
local lastStand = Postretro.defineImpactEvent("last-stand", { tag = "last-stand" }, function(impact)
  local target = impact.target
  return { { when = killingHit(target), ["do"] = { target:setHealth(1) } } }
end)
local laterPellet = Postretro.defineImpactEvent("later-pellet", { tag = "later-pellet" }, function(impact)
  local target = impact.target
  return { { when = target.healthBefore:le(0), ["do"] = { target:setHealth(1) } } }
end)
local deferred = Postretro.defineImpactEvent("deferred", { tag = "deferred" }, function(impact)
  local target = impact.target
  return { { when = killingHit(target), ["do"] = {
    target:setHealth(target.maxHealth, { afterMs = 0 }),
  } } }
end)

function setupLevel()
  return {
    events = { cancelDeath, lastStand, laterPellet, deferred },
    reactions = { count, recover },
    npcEvents = {
      wave:on(Postretro.entersLifeState("dead"), { count }),
      wave:on(Postretro.entersLifeState("alive"), { recover }),
    },
  }
end
"#;

fn authored_world(
    case: &str,
    with_states: bool,
) -> (ScriptCtx, ImpactPolicyRuntime, EntityId, ProgressTracker) {
    let ctx = ScriptCtx::new();
    let table = declare_states(&ctx);
    let runtime = ScriptRuntime::new(
        &PrimitiveRegistry::new(),
        &ScriptRuntimeConfig::default(),
        &ctx,
    )
    .expect("script runtime");
    let manifest = runtime.run_data_script(
        &DataScriptSection {
            compiled_bytes: SCRIPT.as_bytes().to_vec(),
            source_path: "provisional-recovery.luau".into(),
        },
        Path::new("."),
    );
    assert_eq!(manifest.events.len(), 4);
    assert_eq!(manifest.reactions.len(), 2);
    assert_eq!(manifest.npc_events.len(), 2);
    {
        let mut data = ctx.data_registry.borrow_mut();
        data.set_level_reactions(manifest.reactions);
        data.level_npc_events = manifest.npc_events;
        data.recompose(&[]);
    }
    let mut impact = ImpactPolicyRuntime::new(ctx.clone());
    impact.replace_level_events(manifest.events, &[]);
    let (id, progress) = {
        let mut registry = ctx.registry.borrow_mut();
        let id = spawn(&mut registry, with_states.then_some(&table));
        registry
            .set_tags(id, vec!["wave".into(), case.into()])
            .unwrap();
        registry.set_mod_corpse_budget(Some(0));
        assert_eq!(registry.npc_life_state_id(id).is_some(), with_states);
        (id, init_progress(&registry, &[("wave", "wave-clear")]))
    };
    (ctx, impact, id, progress)
}

fn assert_no_settled_death(ctx: &ScriptCtx, progress: &mut ProgressTracker, id: EntityId, hp: f32) {
    let (_, fired) = run_death_sweep_with_progress(&ctx.registry, progress, None);
    assert!(fired.is_empty(), "progress counts only settled deaths");
    let registry = ctx.registry.borrow();
    assert_eq!(health(&registry, id), hp);
    assert_eq!(registry.counted_corpse_count(), 0);
    assert!(!registry.is_leaving_frame(id), "budget zero did not evict");
}

#[test]
fn npc_cancelled_death_fires_authored_wave_count_and_recovery_in_order() {
    let (ctx, mut impact, id, mut progress) = authored_world("cancel", true);
    for name in ["waves.kills", "waves.killsSeenOnRecovery"] {
        ctx.slot_table
            .borrow_mut()
            .insert(
                name.into(),
                SlotRecord::new(SlotSchema {
                    slot_type: SlotType::Number,
                    default: Some(SlotValue::Number(0.0)),
                    range: None,
                    persist: false,
                    readonly: false,
                    ownership: SlotOwnership::Mod,
                    network: ReplicationScope::SharedGlobal,
                    per_owner: false,
                    accumulate: None,
                }),
            )
            .unwrap();
    }
    let bindings = Rc::new(RefCell::new(SystemReactionIrBindings::default()));
    bindings
        .borrow_mut()
        .rebuild(&ctx.data_registry.borrow(), &ctx);
    SystemStateSink::install(&ctx, bindings);
    let mut system = SystemReactionRegistry::new();
    register_system_reaction_primitives(&mut system);

    {
        let mut registry = ctx.registry.borrow_mut();
        hit(&mut registry, id, 3.0);
        impact.evaluate_pending_in_registry(&mut registry);
        assert_eq!(registry.npc_body(id), NpcBody::Corpse);
        assert_eq!(health(&registry, id), 7.0);
        // A later impact in the same tick sees the corpse entry and cancels it.
        hit(&mut registry, id, 1.0);
        impact.evaluate_pending_in_registry(&mut registry);
    }
    assert_no_settled_death(&ctx, &mut progress, id, 10.0);
    assert_eq!(ctx.registry.borrow().npc_body(id), NpcBody::Living);
    dispatch_entries(
        &ctx,
        &SequencedPrimitiveRegistry::new(),
        &ReactionPrimitiveRegistry::new(),
        &system,
    );

    let slots = ctx.slot_table.borrow();
    for name in ["waves.kills", "waves.killsSeenOnRecovery"] {
        assert_eq!(
            slots.get(name).unwrap().value,
            Some(SlotValue::Number(1.0)),
            "{name}"
        );
    }
    drop(slots);

    // The same placed member can still satisfy the progress gate on a real death.
    {
        let mut registry = ctx.registry.borrow_mut();
        hit(&mut registry, id, 3.0);
        impact.evaluate_pending_in_registry(&mut registry);
    }
    let (_, fired) = run_death_sweep_with_progress(&ctx.registry, &mut progress, None);
    assert_eq!(fired, ["wave-clear"]);
    assert!(ctx.registry.borrow().is_leaving_frame(id));
}

#[test]
fn stateless_npc_recovers_from_a_killing_hit_before_the_death_sweep() {
    let (ctx, mut impact, id, mut progress) = authored_world("last-stand", false);
    let capture = LogCapture::start();
    {
        let mut registry = ctx.registry.borrow_mut();
        hit(&mut registry, id, 10.0);
        assert_eq!(health(&registry, id), 0.0);
        impact.evaluate_pending_in_registry(&mut registry);
    }
    assert_no_settled_death(&ctx, &mut progress, id, 1.0);
    capture.assert_not_logged(log::Level::Warn, "cannot revive");
}

#[test]
fn stateless_npc_recovers_on_a_later_pellet_after_splash_in_the_same_tick() {
    let (ctx, mut impact, id, mut progress) = authored_world("later-pellet", false);
    let capture = LogCapture::start();
    let zones = HitZoneStore::new();
    let world = CollisionWorld::default();
    {
        let mut registry = ctx.registry.borrow_mut();
        let mut component = registry
            .get_component::<HealthComponent>(id)
            .unwrap()
            .clone();
        component.hitbox = Some(Hitbox {
            half_extents: Vec3::splat(0.5),
            offset: Vec3::ZERO,
        });
        registry.set_component(id, component).unwrap();
        let weapon = registry.spawn(Transform::default());
        let pawn = registry.spawn(Transform::default());
        let splash = SplashDescriptor {
            radius: 2.0,
            min_fraction: 0.0,
            knockback: None,
            self_damage: false,
        };
        assert!(crate::sim::splash::emit_splash_damage(
            &mut registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            &zones,
            &CombinedCollisionWorld::static_only(&world, MovingBody::Player),
            Vec3::ZERO,
            Vec3::ZERO,
            &splash,
            10.0,
            weapon,
            pawn,
            true,
            "launcher".into(),
            None,
            &mut |registry| impact.evaluate_pending_in_registry(registry),
        ));
        assert_eq!(health(&registry, id), 0.0);

        let pellet = nearest_entity_hit(&registry, &zones, 0.0, -Vec3::Z, Vec3::Z, 5.0, 0.0)
            .expect("a pellet can strike this zero-health enemy before its death settles");
        assert_eq!(pellet.target, id);
        assert!(apply_authorized_weapon_impact_damage(
            &mut registry,
            postretro_entities::LiveFriendlyFire::engine_defaults(),
            weapon,
            Some(pawn),
            &WeaponImpact {
                point: pellet.point,
                normal: pellet.normal,
                direction: Vec3::ZERO,
                zone: pellet.zone,
                target: Some(pellet.target),
                outcome: ActivationOutcome::Hit(DamagePayload {
                    amount: 1.0,
                    impulse: Vec3::ZERO,
                    damage_type: None,
                }),
            },
            "shotgun".into(),
            1.0,
        ));
        impact.evaluate_pending_in_registry(&mut registry);
    }
    assert_no_settled_death(&ctx, &mut progress, id, 1.0);
    capture.assert_not_logged(log::Level::Warn, "cannot revive");
}

#[test]
fn stateless_npc_recovers_from_frame_end_damage_at_the_next_tick_start() {
    let (ctx, mut impact, id, mut progress) = authored_world("deferred", false);
    assert_no_settled_death(&ctx, &mut progress, id, 10.0);
    let capture = LogCapture::start();
    {
        let mut registry = ctx.registry.borrow_mut();
        reactions::dispatch(
            &mut registry,
            &[id],
            &ApplyDamageArgs {
                amount: 10.0,
                damage_type: None,
            },
        )
        .unwrap();
        impact.evaluate_pending_in_registry(&mut registry);
        assert_eq!(
            health(&registry, id),
            0.0,
            "afterMs zero waits for the next tick"
        );
        run_end_of_frame_removal_pass(&mut registry, |_| {
            panic!("frame end removed an unsettled NPC")
        });
        tick_deferred_effects(&mut registry, 1.0 / 60.0);
    }
    assert_no_settled_death(&ctx, &mut progress, id, 10.0);
    capture.assert_not_logged(log::Level::Warn, "cannot revive");
}
