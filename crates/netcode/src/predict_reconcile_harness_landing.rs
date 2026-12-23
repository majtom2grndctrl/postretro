// Co-op landing presentation through the loopback harness: a predicted landing emits once, however often a reconcile replays it.
// See: context/lib/networking.md · context/lib/testing_guide.md

#![cfg(test)]

use postretro_entities::MovementEmission;

use super::predict_reconcile_harness_test_fixtures::{LoopbackHarness, idle_command, light_link};
use crate::emission;

// The landing sound and the first-person landing kick both read this drain.
#[test]
fn reconcile_replay_across_a_landing_adds_no_landed_emission() {
    let mut h = LoopbackHarness::new(light_link());
    h.step_until_predicting(&idle_command());
    let mut landings: Vec<u32> = Vec::new();
    let mut windows = Vec::new();
    for step in 0..120 {
        let mut command = idle_command();
        command.movement.jump_pressed = step == 10;
        h.step(&command);
        windows.extend(h.latest_reconcile_windows.iter().copied());
        // The client's movement drain input, built from forward prediction as
        // the frame loop builds it. Reconcile replay has no route here.
        let pawn = h.client_pawn.expect("armed");
        let mut emissions: Vec<MovementEmission> = Vec::new();
        emission::append_movement_emissions(
            &h.latest_predicted_movement_events,
            &emission::entity_emitter(&h.client_registry, pawn),
            &mut emissions,
        );
        let tick = h.last_sent_client_tick.expect("sent this step");
        let landed = emissions.iter().filter(|e| e.address == "landed");
        landings.extend(landed.map(|_| tick));
    }
    let [landed_at] = landings[..] else {
        panic!("one hop lands once: {landings:?}");
    };
    let replays = windows
        .iter()
        .filter(|window| {
            matches!(window, (Some(acked), Some(last_sent))
                if *acked < landed_at && landed_at <= *last_sent)
        })
        .count();
    assert!(replays > 0, "fixture: a replay must re-run the landing");
}
