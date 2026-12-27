// Tests: quick-melee starts in the host's start lane beside the hand's.
// See: context/lib/networking.md §Combat authority

use super::{HostCommandQueues, ResolvedCommand, neutral_sim_command};
use crate::LaneRefusal;
use postretro_entities::EntityId;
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
    let program = ActivationProgram::new(vec![ActivationStep::Shot], None, 1).unwrap();
    let mut queues = HostCommandQueues::new();
    for tick in 0..2 {
        assert!(queues.ingest(CLIENT, &command(tick, starts)));
    }
    let mut live = None;
    let resolved = (2..=last)
        .map(|tick| {
            assert!(queues.ingest(CLIENT, &command(tick, starts)));
            let resolved = queues.resolve_tick(CLIENT).unwrap();
            if let Some(start) = resolved.command.activation.initiation {
                let swings = start.lane == ActivationLane::Quick;
                let weapon = EntityId::from_raw(if swings { 9 } else { 8 });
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
