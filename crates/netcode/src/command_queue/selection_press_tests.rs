// Attack-mode selection presses on the host's press lane: delivered once, in
// the client's order, behind older starts, bounded, and acknowledged.
// See: context/lib/networking.md §Host input command queue

use super::*;

const CLIENT: u64 = 7;

fn command(client_tick: u32) -> InputCommand {
    let mut command =
        crate::netcode::wire_convert::sim_command_to_input(&neutral_sim_command(0.0), client_tick);
    command.movement.wish_dir = [1.0, 0.0];
    command
}

fn select(command: &mut InputCommand, mode: u32, slot: u8) {
    command.activation.attack_mode_press = mode;
    command.movement.firing_slot = slot;
}

fn start(command: &mut InputCommand) {
    command.activation.initiation = Some(postretro_net::wire::WireActivationToken {
        start_tick: command.client_tick,
        lane: 0,
    });
}

/// Ingest `backlog` after a two-tick stream, then resolve once per new
/// command, recording each resolution's delivered selection.
fn resolve_backlog(
    queues: &mut HostCommandQueues,
    backlog: impl IntoIterator<Item = InputCommand>,
    resolutions: u32,
) -> Vec<(ResolvedCommand, Option<press_edges::DeliveredSelection>)> {
    for tick in 0..2 {
        assert!(queues.ingest(CLIENT, &command(tick)));
    }
    queues.resolve_tick(CLIENT).unwrap();
    let mut next = 2;
    for command in backlog {
        next = command.client_tick + 1;
        assert!(queues.ingest(CLIENT, &command));
    }
    (0..resolutions)
        .map(|offset| {
            queues.ingest(CLIENT, &command(next + offset));
            let resolved = queues.resolve_tick(CLIENT).unwrap();
            let delivered = queues
                .take_delivered_selections()
                .into_iter()
                .find_map(|(client, selection)| (client == CLIENT).then_some(selection));
            (resolved, delivered)
        })
        .collect()
}

// Each press reaches the weapon once, in client-tick order, after an older
// retained start, naming the slot the client fired from when it pressed; no
// other resolution carries a selection, and a retransmit adds none.
#[test]
fn selection_presses_deliver_once_in_order_behind_an_older_start() {
    let mut queues = HostCommandQueues::new();
    let backlog = (2..16).map(|tick| {
        let mut command = command(tick);
        if tick == 3 {
            start(&mut command);
        }
        if tick == 6 {
            select(&mut command, 9, 1);
        }
        if tick == 8 {
            select(&mut command, 4, 1);
        }
        command
    });
    let resolved = resolve_backlog(&mut queues, backlog, 20);
    let started = resolved
        .iter()
        .position(|(resolved, _)| {
            resolved
                .command
                .activation
                .initiation
                .is_some_and(|token| token.start_tick == 3)
        })
        .expect("the start is delivered");
    let selections: Vec<(usize, u32, u32, u8)> = resolved
        .iter()
        .enumerate()
        .filter_map(|(index, (resolved, _))| {
            resolved
                .command
                .attack_mode_press
                .map(|press| (index, press.tick, press.mode, resolved.command.firing_slot))
        })
        .collect();
    assert_eq!(
        selections
            .iter()
            .map(|(_, tick, mode, slot)| (*tick, *mode, *slot))
            .collect::<Vec<_>>(),
        [(6, 9, 1), (8, 4, 1)],
        "each press once, in order, on the slot it was pressed in"
    );
    assert!(
        selections.iter().all(|(index, ..)| *index > started),
        "presses wait behind the older start: {selections:?}, start at {started}"
    );
    // A duplicate retransmit of an observed press is stale and adds nothing.
    let mut duplicate = command(8);
    select(&mut duplicate, 4, 1);
    queues.ingest(CLIENT, &duplicate);
    for _ in 0..4 {
        let resolved = queues.resolve_tick(CLIENT).unwrap();
        assert_eq!(resolved.command.attack_mode_press, None);
    }
}

// The acknowledgement names each delivered press's own tick while later ones
// wait, and the newest press observed once the lane runs empty.
#[test]
fn acknowledgement_names_the_newest_press_once_the_lane_empties() {
    let mut queues = HostCommandQueues::new();
    let backlog = (2..12).map(|tick| {
        let mut command = command(tick);
        if tick == 4 || tick == 7 {
            select(&mut command, tick, 0);
        }
        command
    });
    let acknowledged: Vec<(u32, u32)> = resolve_backlog(&mut queues, backlog, 16)
        .into_iter()
        .filter_map(|(_, delivered)| delivered)
        .map(|delivered| (delivered.press.tick, delivered.acknowledged_tick))
        .collect();
    assert_eq!(acknowledged, [(4, 4), (7, 7)]);
}

// Past the retention bound the newest presses are dropped; the last retained
// press's acknowledgement still covers them, so the owner settles on the
// host's mode within a round trip and its next press converges the host
// (research O10).
#[test]
fn presses_past_the_bound_are_dropped_newest_first_and_acknowledged() {
    const BOUND: u32 = crate::activation_edges::MAX_RETAINED_ACTIVATION_EDGES as u32;
    let mut queues = HostCommandQueues::new();
    let pressed = BOUND + 6;
    let backlog = (2..2 + pressed).map(|tick| {
        let mut command = command(tick);
        select(&mut command, 1 + tick % 3, 0);
        command
    });
    let resolved = resolve_backlog(&mut queues, backlog, pressed + 8);
    let delivered: Vec<_> = resolved
        .iter()
        .filter_map(|(_, delivered)| *delivered)
        .collect();
    assert_eq!(delivered.len(), BOUND as usize, "the bound holds");
    let newest_retained = 2 + BOUND - 1;
    assert_eq!(
        delivered.last().map(|selection| selection.press.tick),
        Some(newest_retained),
        "the newest presses were the ones dropped"
    );
    assert_eq!(
        delivered
            .last()
            .map(|selection| selection.acknowledged_tick),
        Some(2 + pressed - 1),
        "the last delivery acknowledges every press observed, dropped ones too"
    );
}
