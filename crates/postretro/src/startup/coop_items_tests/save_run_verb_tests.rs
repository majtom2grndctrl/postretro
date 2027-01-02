//! `saveRun()` on a host: each guest hears what to save.

use postretro_entities::SystemReactionCommand;
use postretro_entities::reactions::system_commands::{FireOrigin, MachineSource};

use super::*;

const AT: Spot = [160, 0];

fn save_run(coop: &mut Coop) {
    let verb = SystemReactionCommand::SaveRun {
        dispatch_source: "named:test".into(),
        origin: FireOrigin::EveryMachine(MachineSource::OwnState),
    };
    coop.app(HOST).handle_save_verb(verb);
    coop.frames(ROUND_TRIP);
}

/// The last guest's machine dies without a word, and by the time they are back
/// their seat is gone.
fn die_and_rejoin(coop: &mut Coop) {
    let who = coop.friends.len();
    let seat = coop.seat(who);
    let client = coop.party.relay.seats().client_for_seat(seat).unwrap();
    let dead = coop.friends.pop().unwrap();
    coop.party.relay.cut(client);
    coop.until("the host sees them gone", |coop| {
        coop.party.relay.seats().client_for_seat(seat).is_none()
    });
    coop.outlast_the_holds();
    assert!(!coop.party.relay.seats().seats().contains(&seat));
    let (character, saves) = (dead.character, dead.saves.clone());
    drop(dead);
    coop.join_saving(character, saves);
    coop.stand(who, ASIDE[who]);
    coop.frames(ROUND_TRIP);
}

#[test]
fn host_save_run_pushes_guest_character_loadout_for_crash_rejoin() {
    for saves in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut map = room();
        add_point(&mut map, "pocket_gun", AT, &[("per_player", "1")]);
        let mut coop = Coop::hosting(mod_of("{ loadout: [], slots: 2 }", ""), map);
        let who = coop.join_saving(Some(1), Some(dir.path().to_path_buf()));
        coop.stand(who, AT);
        coop.frames(ROUND_TRIP);
        coop.stand(who, ASIDE[who]);
        coop.frames(ROUND_TRIP);
        assert_eq!(coop.arms(who), ["pocket_gun"]);
        if saves {
            save_run(&mut coop);
        }
        die_and_rejoin(&mut coop);
        let expected: &[&str] = if saves { &["pocket_gun"] } else { &[] };
        assert_eq!(coop.arms(who), expected, "saveRun {saves}");
    }
}
