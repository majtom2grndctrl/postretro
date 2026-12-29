// Tests: quick-melee starts in the host's start lane beside the hand's.
// See: context/lib/networking.md §Combat authority

use super::{HostCommandQueues, ResolvedCommand, neutral_sim_command};
use crate::LaneRefusal;
use postretro_entities::EntityId;
use postretro_entities::components::inventory::{HandQuickMelee, Inventory};
use postretro_foundation::{
    ActivationId, ActivationLane, ActivationProgram, ActivationStep, ActivationToken,
};
use postretro_net::wire::{InputCommand, WireActivationToken};

const CLIENT: u64 = 7;
/// The slot every command names: the hand's.
const HAND_SLOT: u8 = 3;
/// Ticks each weapon recovers, and the quick swing's live ticks.
const HAND_RECOVERY: u32 = 40;
const QUICK_RECOVERY: u32 = 20;
const LIVE: u32 = 8;

fn token(start_tick: u32, lane: ActivationLane) -> ActivationToken {
    ActivationToken { start_tick, lane }
}

fn quick(start_tick: u32) -> ActivationToken {
    token(start_tick, ActivationLane::Quick)
}

fn primary(start_tick: u32) -> ActivationToken {
    token(start_tick, ActivationLane::Primary)
}

/// A pawn whose own quick weapon is entity 9, with two guns: the one in [`HAND_SLOT`],
/// and one in the next slot that swings entity 10.
fn armed() -> Inventory {
    let mut inventory = Inventory {
        own_quick_melee: Some(EntityId::from_raw(9)),
        ..Inventory::default()
    };
    let hand = usize::from(HAND_SLOT);
    inventory.wieldables[hand] = Some(EntityId::from_raw(8));
    inventory.wieldables[hand + 1] = Some(EntityId::from_raw(7));
    inventory.hand_quick_melee[hand + 1] = HandQuickMelee::Weapon(EntityId::from_raw(10));
    inventory
}

fn command(tick: u32, starts: &[ActivationToken]) -> InputCommand {
    let mut command = crate::wire_convert::sim_command_to_input(&neutral_sim_command(0.0), tick);
    command.movement.firing_slot = HAND_SLOT;
    command.activation.initiation =
        starts
            .iter()
            .find(|start| start.start_tick == tick)
            .map(|start| WireActivationToken {
                start_tick: tick,
                lane: start.lane as u8,
            });
    command
}

/// Resolve one command a tick while the host runs every start it is given: a
/// shot at once, a quick swing over [`LIVE`] ticks.
fn play(starts: &[ActivationToken], last: u32) -> (HostCommandQueues, Vec<ResolvedCommand>) {
    play_holding(|_| HAND_SLOT, starts, last)
}

/// [`play`], with the weapon of slot `hand(tick)` in the client's hand on each tick.
fn play_holding(
    hand: impl Fn(u32) -> u8,
    starts: &[ActivationToken],
    last: u32,
) -> (HostCommandQueues, Vec<ResolvedCommand>) {
    let inventory = armed();
    let command = |tick, starts| {
        let mut command = command(tick, starts);
        command.movement.firing_slot = hand(tick);
        command
    };
    let program = ActivationProgram::new(vec![ActivationStep::Shot], None, 1).unwrap();
    let mut queues = HostCommandQueues::new();
    for tick in 0..2 {
        assert!(queues.ingest(CLIENT, &command(tick, starts)));
    }
    let mut live = None;
    let resolved = (2..=last)
        .map(|tick| {
            assert!(queues.ingest(CLIENT, &command(tick, starts)));
            queues.note_start_slots(CLIENT, inventory.quick_start_slots(), Default::default());
            let resolved = queues.resolve_tick(CLIENT).unwrap();
            if let Some(start) = resolved.command.activation.initiation {
                let swings = start.lane == ActivationLane::Quick;
                let held = usize::from(queues.start_hand_slot(CLIENT, start).unwrap());
                let weapon = if swings {
                    inventory.quick_melee_over_slot(held).unwrap()
                } else {
                    inventory.wieldables[held].unwrap()
                };
                let recovery = if swings {
                    QUICK_RECOVERY
                } else {
                    HAND_RECOVERY
                };
                let id = ActivationId {
                    pawn: 1,
                    token: start,
                };
                assert!(
                    queues
                        .activations
                        .accept(CLIENT, id, weapon, &program, tick)
                );
                queues.activation_admitted(CLIENT, start, false);
                queues.activation_recovery_began(CLIENT, start, weapon, recovery, None, false);
                live = Some((id, tick + if swings { LIVE - 1 } else { 0 }));
            }
            if let Some((id, _)) = live.filter(|(_, ends)| *ends == tick) {
                queues.activations.terminal(CLIENT, id, tick);
                queues.activation_ran_out(CLIENT, id.token);
                live = None;
            }
            resolved
        })
        .collect();
    (queues, resolved)
}

/// Each start delivered, with the client tick it was delivered on.
fn delivered(resolved: &[ResolvedCommand]) -> Vec<(u32, ActivationToken)> {
    let start = |resolved: &ResolvedCommand| {
        let start = resolved.command.activation.initiation?;
        Some((resolved.client_tick, start))
    };
    resolved.iter().filter_map(start).collect()
}

#[test]
fn a_quick_start_leaves_the_hands_slot_and_recovery_alone() {
    let starts = [
        primary(5),
        quick(10),
        quick(10 + QUICK_RECOVERY),
        primary(5 + HAND_RECOVERY),
    ];
    let (_, resolved) = play(&starts, 60);
    assert_eq!(
        delivered(&resolved),
        starts.map(|start| (start.start_tick, start)),
        "every start on its own tick"
    );
    assert!(
        resolved
            .iter()
            .all(|resolved| resolved.command.firing_slot == HAND_SLOT)
    );
}

#[test]
fn a_quick_start_inside_its_own_recovery_is_refused_whatever_the_hand_is_ready_for() {
    let early = quick(10 + QUICK_RECOVERY - 1);
    let (queues, resolved) = play(&[quick(10), early], 60);
    assert_eq!(delivered(&resolved), [(10, quick(10))]);
    assert_eq!(
        queues.lane_refusal(CLIENT, early),
        Some(LaneRefusal::ClientHalf)
    );
}

#[test]
fn a_start_claiming_a_tick_of_the_other_weapons_swing_is_refused() {
    for (claimed, admitted) in [(10 + LIVE - 1, false), (10 + LIVE, true)] {
        let (queues, resolved) = play(&[quick(10), primary(claimed)], 60);
        assert_eq!(delivered(&resolved).len(), 1 + usize::from(admitted));
        let refusal = (!admitted).then_some(LaneRefusal::ClientHalf);
        assert_eq!(queues.lane_refusal(CLIENT, primary(claimed)), refusal);
    }
}

#[test]
fn each_quick_weapon_waits_for_its_own_recovery_however_often_the_guns_are_swapped() {
    let other = 10 + LIVE;
    let hand = |tick: u32| HAND_SLOT + u8::from((other..other + LIVE + 1).contains(&tick));
    // The second gun's weapon is ready while the first's recovers. Swapping back finds
    // that recovery where it was.
    let starts = [
        quick(10),
        quick(other),
        quick(10 + QUICK_RECOVERY - 1),
        quick(10 + QUICK_RECOVERY),
    ];
    let (queues, resolved) = play_holding(hand, &starts, 60);
    let admitted = [starts[0], starts[1], starts[3]];
    assert_eq!(
        delivered(&resolved),
        admitted.map(|start| (start.start_tick, start))
    );
    assert_eq!(
        queues.lane_refusal(CLIENT, starts[2]),
        Some(LaneRefusal::ClientHalf)
    );

    // Whoever swaps once a swing gets no more of either weapon than its recovery gives.
    let swapped = |tick: u32| HAND_SLOT + u8::from((tick / LIVE) % 2 == 1);
    let starts: Vec<_> = (2..15).map(|nth| quick(nth * LIVE)).collect();
    let (_, resolved) = play_holding(swapped, &starts, 130);
    for slot in [HAND_SLOT, HAND_SLOT + 1] {
        let ticks: Vec<_> = delivered(&resolved)
            .iter()
            .map(|(tick, _)| *tick)
            .filter(|tick| swapped(*tick) == slot)
            .collect();
        assert!(ticks.len() > 2, "fixture: {ticks:?}");
        let apart = ticks.windows(2).map(|pair| pair[1] - pair[0]);
        assert!(apart.min() >= Some(QUICK_RECOVERY), "{ticks:?}");
    }
}
