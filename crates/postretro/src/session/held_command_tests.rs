//! What every command kind does while its level is held.
//! See: context/lib/scripting.md §12 (Commands to a held level)

use std::collections::BTreeSet;

use postretro_entities::reactions::system_commands::SystemReactionKind;
use postretro_entities::{
    EntityId, NamedReaction, PrimitiveDescriptor, ReactionDescriptor, SequenceStep, SequenceTarget,
    Transform,
};
use postretro_foundation::{ATTACK_POOL_PRIMITIVES, GHOST_LINK_PRIMITIVES};
use postretro_scripting_core::reaction_dispatch::fire_named_event_with_sequences;

use super::*;

/// What a command does while its level is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    AtOnce,
    /// It waits when `CommandTarget::waits` says so of whom it addresses.
    ByTarget,
}
use Answer::{AtOnce, ByTarget};

/// Every primitive a reaction may aim at a tag or a group, but the ghost links'.
/// `addSlot` is no registered primitive; it writes a player's own state, and
/// applies at once.
const BY_TAG: &[(&str, Answer)] = &[
    ("applyDamage", ByTarget),
    ("applyStatus", ByTarget),
    ("armSeam", ByTarget),
    ("armTeleporter", ByTarget),
    ("armTrigger", ByTarget),
    ("clearStatus", ByTarget),
    ("disarmSeam", ByTarget),
    ("disarmTeleporter", ByTarget),
    ("disarmTrigger", ByTarget),
    ("equipNpc", ByTarget),
    ("grantHealth", ByTarget),
    ("grantLayer", ByTarget),
    ("grantResource", ByTarget),
    ("moverGoToPathNode", ByTarget),
    ("moverReverse", ByTarget),
    ("moverSetBlockPolicy", ByTarget),
    ("moverSetSpinRate", ByTarget),
    ("moverStart", ByTarget),
    ("moverStop", ByTarget),
    ("respawn", ByTarget),
    ("setAnimationState", ByTarget),
    ("setEmissiveAnimation", ByTarget),
    ("setEmissiveBrightness", ByTarget),
    ("setEmissiveColor", ByTarget),
    ("setEmitterRate", ByTarget),
    ("setFogAnimation", ByTarget),
    ("setFogDensity", ByTarget),
    ("setFogEdgeSoftness", ByTarget),
    ("setFogFalloff", ByTarget),
    ("setFogGlow", ByTarget),
    ("setFogParams", ByTarget),
    ("setLifeState", ByTarget),
    ("setLightAnimation", ByTarget),
    ("spawnFromSpawner", ByTarget),
    ("takeResource", ByTarget),
    ("transact", ByTarget),
    ("updateNpcState", ByTarget),
    ("wieldNpc", ByTarget),
];

/// The primitives a step on one entity runs and a tag or a group cannot.
const BY_ENTITY_ALONE: &[(&str, Answer)] = &[
    ("fireItemSpawn", ByTarget),
    ("fireTrap", ByTarget),
    ("startTrap", ByTarget),
    ("stopTrap", ByTarget),
];

/// Every step with no entity target. None reaches what a level holds. A new kind
/// does not compile until it is here.
fn system(kind: SystemReactionKind) -> Answer {
    use SystemReactionKind as S;
    match kind {
        S::PlaySound
        | S::SpawnParticles
        | S::Rumble
        | S::FlashScreen
        | S::Vignette
        | S::ScreenShake
        | S::ShowDialog
        | S::OpenMenu
        | S::CloseDialog
        | S::LoadLevel
        | S::RestartLevel
        | S::ReturnToFrontend
        | S::LeaveSession
        | S::EndSession
        | S::HostSession
        | S::JoinSession
        | S::ContinueRun
        | S::NewRun
        | S::DeleteRun
        | S::SelectCharacter
        | S::CreateCharacter
        | S::DeleteCharacter
        | S::Checkpoint
        | S::SaveRun
        | S::SetState
        | S::SetSentiment
        | S::AdjustSentiment
        | S::SetFriendlyFire
        | S::SetGhostAudio
        | S::SetSkyControl
        | S::PlaySkyControl
        | S::CellWrite
        | S::AppendText
        | S::BackspaceText
        | S::ClearText => Answer::AtOnce,
    }
}

fn scripting() -> ScriptingCore {
    let (scripting, _) = build_scripting_core(&mut StartupTimings::new()).unwrap();
    scripting
}

fn fire(scripting: &ScriptingCore, descriptor: ReactionDescriptor) {
    let ctx = &scripting.script_ctx;
    let mut data = postretro_scripting_core::data_registry::DataRegistry::new();
    data.populate_level(
        vec![NamedReaction {
            name: "act".into(),
            unnamed: false,
            descriptor,
        }],
        Vec::new(),
        &[],
    );
    let _ = fire_named_event_with_sequences(
        "act",
        &data,
        &scripting.sequence_registry,
        &scripting.reaction_registry,
        &scripting.system_registry,
        ctx,
        None,
    );
}

fn on_tag(primitive: &str) -> ReactionDescriptor {
    ReactionDescriptor::Primitive(PrimitiveDescriptor {
        primitive: primitive.into(),
        target: None,
        kind: None,
        tag: Some("door".into()),
        on_complete: None,
        args: serde_json::Value::Null,
    })
}

fn on_entity(primitive: &str, id: EntityId) -> ReactionDescriptor {
    ReactionDescriptor::Sequence(vec![SequenceStep {
        id: SequenceTarget::Entity(id),
        primitive: primitive.into(),
        args: serde_json::Value::Null,
    }])
}

/// Production change this catches: a primitive registered with no answer here,
/// and one that reaches a held level at once.
#[test]
fn every_primitive_a_reaction_aims_waits_as_its_answer_says() {
    let scripting = scripting();
    let ctx = &scripting.script_ctx;
    let registered: BTreeSet<&str> = scripting.reaction_registry.names().collect();
    let by_tag = || {
        let ghost_links = GHOST_LINK_PRIMITIVES.iter().map(|name| (*name, ByTarget));
        BY_TAG.iter().copied().chain(ghost_links)
    };
    let answered: BTreeSet<&str> = by_tag().map(|(name, _)| name).collect();
    assert_eq!(registered, answered);

    let by_entity = || {
        let attack_pools = ATTACK_POOL_PRIMITIVES.iter().map(|name| (*name, ByTarget));
        BY_ENTITY_ALONE.iter().copied().chain(attack_pools)
    };
    let steps: BTreeSet<&str> = scripting
        .sequence_registry
        .names()
        .filter(|name| !answered.contains(name) && !matches!(*name, "wait" | "fire"))
        .collect();
    let answered: BTreeSet<&str> = by_entity().map(|(name, _)| name).collect();
    assert_eq!(steps, answered);

    let placed = ctx.registry.borrow_mut().spawn(Transform::default());
    ctx.registry.borrow_mut().hold_level();
    let fires = by_tag()
        .map(|(name, answer)| (name, answer, on_tag(name)))
        .chain(by_entity().map(|(name, answer)| (name, answer, on_entity(name, placed))));
    let owner_state = ("addSlot", AtOnce, on_tag("addSlot"));
    for (name, answer, descriptor) in fires.chain([owner_state]) {
        fire(&scripting, descriptor);
        let kept = ctx.held_commands.take().len();
        assert_eq!(kept, usize::from(answer == ByTarget), "{name}");
    }
}

/// Production change this catches: a step on no entity that waits for the level.
#[test]
fn a_step_on_no_entity_never_waits() {
    let scripting = scripting();
    let ctx = &scripting.script_ctx;
    ctx.registry.borrow_mut().hold_level();
    for kind in SystemReactionKind::ALL {
        assert_eq!(system(*kind), AtOnce);
        fire(
            &scripting,
            ReactionDescriptor::Sequence(vec![SequenceStep {
                id: SequenceTarget::System,
                primitive: kind.primitive_name().into(),
                args: serde_json::Value::Null,
            }]),
        );
        assert!(ctx.held_commands.is_empty(), "{kind:?}");
    }
}
