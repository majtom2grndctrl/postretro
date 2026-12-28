// What an attack that fired, was skipped or was withheld leaves on its brain:
// cooldowns, and the activity's fired and held counts.
// See: context/lib/entity_model.md §7c

use postretro_entities::components::brain::BrainComponent;
use postretro_foundation::{ActionVerb, BehaviorActivityDescriptor, BehaviorLayerDescriptor};

use crate::weapon_controller::{SkippedShot, WithheldStart};
use crate::{attack_turns, clip_clock};

/// What a shot or a swing does to its attack's cooldown.
pub(crate) struct AttackCooldown {
    /// What this run leaves of it, below 0 for one that ran out inside it.
    pub(crate) recovery_ms: f32,
    /// `false` leaves the one running: an earlier moment of the same pass of the
    /// clip started it.
    pub(crate) starts: bool,
    /// The pass of the clip a swing at a clip moment belongs to.
    pub(crate) pass: Option<u32>,
    /// No clip timed it, so it was the one strike of its entry.
    pub(crate) spends_entry: bool,
    /// The entry that pressed it (`ClipClock::entry`). A later one counts it only
    /// at a leaf with no attack of its own (`counts_at_leaf`).
    pub(crate) entry: u32,
}

impl AttackCooldown {
    /// A gun's shot, which always starts it.
    pub(crate) fn restart(recovery_ms: f32, spends_entry: bool, entry: u32) -> Self {
        Self {
            recovery_ms,
            starts: true,
            pass: None,
            spends_entry,
            entry,
        }
    }

    /// The pass whose cooldown it starts.
    pub(crate) fn pass_started(&self) -> Option<u32> {
        self.pass.filter(|_| self.starts)
    }
}

/// Whether a shot or a blow of `attack`, pressed in entry `entry`, counts at the
/// active leaf: as the attack of the entry under way, or at a leaf that has none
/// of its own to use up.
fn counts_at_leaf(
    brain: &BrainComponent,
    attack: &str,
    entry: u32,
    path_attack: Option<u16>,
) -> bool {
    if brain.clip_clock.entry == entry {
        return path_attack
            .is_none_or(|path| attack_turns::attack_name(&brain.graph, path) == Some(attack));
    }
    let attacks = |activity: &BehaviorActivityDescriptor| {
        matches!(activity.action, Some(ActionVerb::Attack { .. }))
            || matches!(
                activity.layers.get("offense"),
                Some(BehaviorLayerDescriptor::Selector(_))
            )
    };
    !(0..brain.active_depth())
        .filter_map(|depth| brain.activity_at_depth(depth))
        .any(|(_, activity)| attacks(activity))
}

/// Commit a fired attack's cooldown and fire counts. A burst shot or a charged
/// blow that lands in a later entry, or once the path fires another attack,
/// counts for the attack that started it: it restarts that attack's cooldown but
/// leaves the active leaf's moments, so the leaf's own attack still fires, and
/// its fire count, unless the leaf has no attack (E16, research O8).
pub(super) fn commit_attack_fire(
    registry: &mut postretro_entities::EntityRegistry,
    actor: postretro_entities::EntityId,
    attack_name: String,
    cooldown: AttackCooldown,
    path_attack: Option<u16>,
) -> bool {
    let Ok(mut brain) = registry.get_component::<BrainComponent>(actor).cloned() else {
        return false;
    };
    let counts = counts_at_leaf(&brain, &attack_name, cooldown.entry, path_attack);
    if cooldown.starts {
        brain
            .attack_cooldown_remaining_ms
            .insert(attack_name, cooldown.recovery_ms.max(0.0));
    }
    if counts {
        if brain.clip_clock.entry == cooldown.entry {
            let started = cooldown.pass_started();
            brain.clip_clock.cooldown_pass = started.or(brain.clip_clock.cooldown_pass);
            if cooldown.spends_entry {
                clip_clock::spend_entry(&mut brain);
            }
            // A swing begun under an open gate is committed, though the enemy
            // stood down earlier in this entry.
            if brain.acts() {
                brain.clip_clock.stood_down = false;
            }
        }
        brain.record_successful_attack_fire();
    } else {
        brain.record_attack_fire_above_leaf();
    }
    registry.set_component(actor, brain).is_ok()
}

/// A launched shot or a swing of `attack` ends that attack's hold, so its next hold counts again. Another attack's leaves it.
pub(super) fn end_held_hold(
    registry: &mut postretro_entities::EntityRegistry,
    actor: postretro_entities::EntityId,
    attack: &str,
) {
    // Writes only when the attack holds: most shots end nothing.
    let Ok(brain) = registry.get_component::<BrainComponent>(actor) else {
        return;
    };
    if !brain.holds(attack) {
        return;
    }
    let mut brain = brain.clone();
    brain.end_held_hold(attack);
    let _ = registry.set_component(actor, brain);
}

/// A skipped burst shot restarts its attack's cooldown as a fired one does,
/// adding nothing to `attacksFiredInActivity`; one the near-path test held
/// counts in `attacksHeldInActivity` at every depth on the path now, except
/// that a held shot of an earlier entry, or of an attack the active path no
/// longer fires, leaves the leaf's count unless the leaf has no attack, as
/// `commit_attack_fire` does for a fired one (E16, O8).
pub(super) fn commit_skipped_shot(
    registry: &mut postretro_entities::EntityRegistry,
    actor: postretro_entities::EntityId,
    skipped: SkippedShot,
    path_attack: Option<u16>,
) {
    let Ok(mut brain) = registry.get_component::<BrainComponent>(actor).cloned() else {
        return;
    };
    let counts = counts_at_leaf(&brain, &skipped.attack_name, skipped.entry, path_attack);
    let held = skipped.held;
    brain
        .attack_cooldown_remaining_ms
        .insert(skipped.attack_name, skipped.recovery_ms);
    if held {
        if counts {
            brain.record_held_shot();
        } else {
            brain.record_held_shot_above_leaf();
        }
    }
    let _ = registry.set_component(actor, brain);
}

/// An attack the shot line or the near-path test held did not start. A clip
/// moment that whiffed counts once; an attack with no clip moment counts once
/// per hold (`BrainComponent::record_held_hold`).
pub(super) fn commit_withheld_start(
    registry: &mut postretro_entities::EntityRegistry,
    actor: postretro_entities::EntityId,
    withheld: &WithheldStart,
) {
    if !withheld.held {
        return;
    }
    let Ok(brain) = registry.get_component::<BrainComponent>(actor) else {
        return;
    };
    // A hold already counted at every depth changes nothing on later ticks.
    if !withheld.clip_moment && brain.held_hold_counted(&withheld.attack_name) {
        return;
    }
    let mut brain = brain.clone();
    if withheld.clip_moment {
        brain.record_held_shot();
    } else {
        brain.record_held_hold(&withheld.attack_name);
    }
    let _ = registry.set_component(actor, brain);
}
