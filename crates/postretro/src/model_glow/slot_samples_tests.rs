// Tests: a weapon that takes another's slot on a client shows and keeps its own
// heat and cell, never the ones the host last sampled there.
// See: context/lib/networking.md

use postretro_entities::components::inventory::Inventory;

use super::super::glow_test_fixtures::*;

const ALARM: f32 = 9.0;

fn shown(stage: &mut Stage) -> f32 {
    stage.frame();
    stage.glow.first_person().unwrap().strength()
}

// The host names a slot, not a weapon, and its tuning arrives ahead of its
// samples: the new weapon reads the old one's until they catch up.
#[test]
fn a_weapon_that_takes_a_slot_never_shows_or_keeps_the_last_ones_samples() {
    for emptied in [false, true] {
        let mut stage = Stage::client(vec![
            heat_weapon("blaster", Some(steady(ALARM))),
            heat_weapon("repeater", Some(steady(ALARM))),
            cell_weapon("bolter"),
            cell_weapon("lancer"),
        ]);
        let pawn = stage.spawn_pawn();
        stage.give(pawn, 0, "blaster");
        stage.give(pawn, 1, "bolter");
        let hold = |stage: &mut Stage, slot| {
            stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = slot);
        };
        let replace = |stage: &mut Stage, slot, name| {
            if emptied {
                stage.edit::<Inventory>(pawn, |inventory| inventory.wieldables[slot] = None);
                stage.frames(3);
            }
            stage.give(pawn, slot, name);
        };
        stage.host_samples(heat_samples(0, 90.0, true));
        assert_eq!(shown(&mut stage), ALARM);

        replace(&mut stage, 0, "repeater");
        assert_eq!(shown(&mut stage), 0.0, "not sampled yet");
        assert_eq!(shown(&mut stage), 0.0, "nor a frame later");
        // Put away before the host samples it, it stays unknown.
        hold(&mut stage, 1);
        stage.host_samples(cell_samples(1, 5.0));
        assert_eq!(shown(&mut stage), 0.25);
        hold(&mut stage, 0);
        assert_eq!(shown(&mut stage), 0.0, "drawn again, never sampled");
        // Its own count, and so do ones that match the last weapon's.
        stage.host_samples(heat_samples(0, 50.0, false));
        assert_eq!(shown(&mut stage), 0.5);
        stage.host_samples(heat_samples(0, 90.0, true));
        assert_eq!(shown(&mut stage), ALARM);

        // A cell alike: unsampled, it shows full.
        hold(&mut stage, 1);
        stage.host_samples(cell_samples(1, 5.0));
        assert_eq!(shown(&mut stage), 0.25);
        replace(&mut stage, 1, "lancer");
        assert_eq!(shown(&mut stage), 1.0);
        stage.host_samples(cell_samples(1, 10.0));
        assert_eq!(shown(&mut stage), 0.5);
    }
}

// A weapon that keeps its slot is never doubted, nor is the first one seen in
// a slot: its samples may arrive before it does.
#[test]
fn the_first_weapon_in_a_slot_takes_the_samples_already_there() {
    let mut stage = Stage::client(vec![heat_weapon("blaster", None)]);
    let pawn = stage.spawn_pawn();
    stage.host_samples(heat_samples(0, 90.0, false));
    stage.frames(2);
    stage.give(pawn, 0, "blaster");
    assert_eq!(shown(&mut stage), 0.9);
    stage.frames(2);
    assert_eq!(shown(&mut stage), 0.9);
}
