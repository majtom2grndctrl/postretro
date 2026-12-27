// What a brain lets go of at once: everything of its fight when its aggro gate
// closes, and everything of a pawn that respawned. Turns stay for the swings
// already out.
// See: context/lib/entity_model.md §7c

use super::BrainComponent;
use crate::registry::EntityId;

impl BrainComponent {
    /// The closed gate's stand-down, for a run that finds the gate reopened
    /// since a close it has not yet run under: the target, its retaliation
    /// mark and combat slot drop, every request and wait clock ends, and every
    /// turn but one whose attack `swing_open` names, and the path reseats to
    /// `initial`. Returns whether the path moved.
    pub fn stand_down_closed_gate(&mut self, swing_open: impl Fn(u16) -> bool) -> bool {
        self.drop_target();
        self.attack_turns.stand_down(swing_open);
        !self.is_seated_at_initial() && self.reseat_to_initial()
    }

    /// The respawn drop: forget what this NPC keeps about every pawn that
    /// respawned since it was stamped. `life_of` gives a pawn's life counter
    /// now, `None` for an entity that is no pawn. A target lost this way
    /// frees its combat slot and retaliation mark; turns on the pawn end
    /// (arbitration records their refresh and stops a burst on them), but for a
    /// begun release's, which waits for its moment, and one whose attack
    /// `swing_open` names, which waits for the window to close; the wait clock
    /// and request on it clear; its ledger entry and meter go, so it is noticed
    /// again through a fresh fill. Returns whether the target dropped.
    pub fn drop_respawned(
        &mut self,
        life_of: impl Fn(EntityId) -> Option<u32>,
        swing_open: impl Fn(u16) -> bool,
    ) -> bool {
        let stale = |pawn: EntityId, life: u32| life_of(pawn).is_some_and(|now| now != life);
        let target_dropped = self
            .acquired_target
            .is_some_and(|target| stale(target, self.acquired_target_life));
        if target_dropped {
            self.drop_target();
        }
        let underway = self.attack_turns.underway;
        self.attack_turns.retain_held(|turn| {
            !stale(turn.target, turn.target_life)
                || underway.is_some_and(|underway| underway.keeps_turn_of(turn.attack))
                || swing_open(turn.attack)
        });
        if self
            .attack_turns
            .wait
            .is_some_and(|wait| stale(wait.target, wait.target_life))
        {
            self.attack_turns.wait = None;
        }
        if self
            .attack_turns
            .request
            .is_some_and(|request| stale(request.target, request.target_life))
        {
            self.attack_turns.request = None;
        }
        for entry in self.recent_attackers.iter_mut() {
            if entry.is_some_and(|entry| stale(entry.attacker, entry.life)) {
                *entry = None;
            }
        }
        self.awareness
            .forget_where(|meter| stale(meter.candidate, meter.life));
        target_dropped
    }

    fn drop_target(&mut self) {
        self.acquired_target = None;
        self.acquired_target_life = 0;
        self.retaliation_acquired_target = None;
        self.combat_slot = None;
        self.combat_slot_hold_ticks = 0;
        self.beyond_tactical_range = false;
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::super::tests::authored_graph;
    use super::super::{AttackPoolId, HeldTurn, ResolvedDraws, WaitClock};
    use super::*;

    fn turn(attack: u16, target: EntityId) -> HeldTurn {
        HeldTurn {
            attack,
            target,
            target_life: 0,
            pool: AttackPoolId::Default,
            draws: ResolvedDraws::NONE,
            until_cooldown: true,
            granted_tick: 1,
            stood_down: false,
        }
    }

    // P47: the respawn drop forgets, for every pawn whose life moved on since
    // it was stamped, the target with its slot and retaliation mark, turns,
    // wait clock, request, ledger entry and meter; another pawn's stay, and so
    // does the turn of a swing still open.
    #[test]
    fn drop_respawned_forgets_only_what_was_kept_about_an_earlier_life() {
        let respawned = EntityId::from_raw(7);
        let other = EntityId::from_raw(8);
        let mut brain = BrainComponent::from_graph(&authored_graph());
        brain.acquired_target = Some(respawned);
        brain.retaliation_acquired_target = Some(respawned);
        brain.combat_slot = Some(Vec3::X);
        brain.combat_slot_hold_ticks = 5;
        for (target, attack) in [(respawned, 0), (other, 1), (respawned, 2)] {
            assert!(brain.attack_turns.hold(turn(attack, target)));
        }
        brain.attack_turns.wait = Some(WaitClock {
            since_tick: 3,
            target: respawned,
            target_life: 0,
        });
        brain.record_attacker_damage_in_life(respawned, 4.0, 0);
        brain.record_attacker_damage_in_life(other, 2.0, 0);
        brain.awareness.record_hit(respawned, 3.0, 0);
        brain.awareness.record_hit(other, 3.0, 0);
        let life_of = |pawn: EntityId| Some(u32::from(pawn == respawned));
        let held = |brain: &BrainComponent| -> Vec<u16> {
            brain.attack_turns.held().map(|turn| turn.attack).collect()
        };

        assert!(
            brain.drop_respawned(life_of, |attack| attack == 2),
            "the target dropped"
        );
        assert_eq!(brain.acquired_target, None);
        assert_eq!(brain.retaliation_acquired_target, None);
        assert_eq!(brain.combat_slot, None);
        assert_eq!(brain.combat_slot_hold_ticks, 0);
        assert_eq!(held(&brain), [1, 2]);
        assert_eq!(brain.attack_turns.wait, None);
        assert_eq!(brain.recent_attacker(respawned), None);
        assert!(brain.recent_attacker(other).is_some());
        assert!(brain.awareness.meter(respawned).is_none());
        assert!(brain.awareness.meter(other).is_some());
        assert!(
            !brain.drop_respawned(life_of, |_| false),
            "nothing left to drop: a stored difference, applied once"
        );
        assert_eq!(held(&brain), [1], "its window has closed");
        // A pawn that is no pawn of the pass drops nothing.
        brain.record_attacker_damage_in_life(other, 1.0, 5);
        brain.drop_respawned(|_| None, |_| false);
        assert!(brain.recent_attacker(other).is_some());
    }

    // P41: a close latches until the NPC's next run, whatever opens the gate
    // again before it; the stand-down that run applies drops the target, its
    // slot and turns, and leaves the meters the close emptied. The turn of a
    // swing still open counts on, and starts nothing.
    #[test]
    fn closing_the_aggro_gate_latches_its_stand_down_until_the_next_run() {
        let target = EntityId::from_raw(7);
        let mut brain = BrainComponent::from_graph(&authored_graph());
        brain.awareness.record_hit(target, 3.0, 0);
        brain.acquired_target = Some(target);
        brain.combat_slot = Some(Vec3::X);
        brain.combat_slot_hold_ticks = 5;
        brain.beyond_tactical_range = true;
        for attack in [0, 1] {
            assert!(brain.attack_turns.hold(turn(attack, target)));
        }
        assert!(!brain.aggro_closed_since_run, "a fresh brain has no close");

        brain.set_aggro_armed(false);
        brain.set_aggro_armed(true);
        assert!(brain.aggro_armed);
        assert!(brain.aggro_closed_since_run, "the reopen keeps the latch");
        assert!(brain.awareness.is_empty(), "the close emptied the meters");
        assert_eq!(
            brain.acquired_target,
            Some(target),
            "the target stands until the run"
        );

        brain.stand_down_closed_gate(|attack| attack == 1);
        assert_eq!(brain.acquired_target, None);
        assert_eq!(brain.combat_slot, None);
        assert_eq!(brain.combat_slot_hold_ticks, 0);
        assert!(!brain.beyond_tactical_range);
        let held: Vec<_> = brain.attack_turns.held().map(|turn| turn.attack).collect();
        assert_eq!(held, [1], "its swing is open");
        assert!(!brain.attack_turns.holds_any(), "and it attacks on none");
        assert!(brain.is_seated_at_initial());
    }
}
