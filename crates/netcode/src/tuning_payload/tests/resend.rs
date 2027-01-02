// Tests: what the host's look for changed tuning finds on a player with every
// block, and what a client holds after a payload it had to refuse.
// See: context/lib/networking.md §What gates, and what replicates instead

use std::collections::BTreeMap;
use std::sync::Arc;

use postretro_entities::data_descriptors::LifeStatesDescriptor;
use postretro_entities::registry::{EntityRegistry, Transform};
use postretro_foundation::LifeStateProfile;
use postretro_net::wire::{self, ServerControlMessage};

use super::clips::descriptor;
use super::*;
use crate::life_state_tables::LifeStateTables;
use crate::tuning_resend::{SentTuning, diff_live_for_test, tuning_control_if_changed};
use crate::{replace_client_tuning, tuning_payload_for_pawn};

const CLIENT: u64 = 7;

/// A player who moves, sounds their jumps and can be down.
fn player() -> EntityTypeDescriptor {
    let states = ["alive", "down"].map(|name| (name.to_string(), LifeStateProfile::default()));
    let mut movement = movement_descriptor();
    movement.sounds = Some(Default::default());
    EntityTypeDescriptor {
        movement: Some(movement),
        life_states: Some(LifeStatesDescriptor {
            initial: "alive".into(),
            states: BTreeMap::from(states),
            npc_states: Default::default(),
            rejoin: Default::default(),
            state_ids: Arc::new(BTreeMap::from([("alive".into(), 0), ("down".into(), 2)])),
            table_revision: 4,
        }),
        ..descriptor("player")
    }
}

#[test]
fn a_players_movement_and_life_states_go_out_when_they_change_and_not_before() {
    let mut registry = EntityRegistry::new();
    let pawn = registry.spawn(Transform::default());
    let environment = host_environment();
    let names = ["alive", "npc_only", "down"].map(String::from);
    let sent = tuning_payload_for_pawn(&registry, pawn, &[player()], None, &environment, &names, 4);
    assert_eq!(sent.life_state_names.len(), 2);
    let changed = |change: &dyn Fn(&mut EntityTypeDescriptor), names: &[String], revision| {
        let mut player = player();
        change(&mut player);
        let player = [player];
        diff_live_for_test(
            &sent,
            &registry,
            pawn,
            &player,
            None,
            &environment,
            names,
            revision,
        )
        .map(|bytes| {
            let update: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let keys = update.as_object().unwrap().keys().cloned();
            keys.filter(|key| key != "epoch").collect::<Vec<_>>()
        })
    };
    let movement = Some(vec!["movement".to_string()]);
    let life_states = Some(vec!["life_states".to_string()]);

    assert_eq!(changed(&|_| {}, &names, 4), None);
    let looks_and_sounds = |player: &mut EntityTypeDescriptor| {
        let movement = player.movement.as_mut().unwrap();
        (movement.view_feel, movement.sounds) = (None, None);
    };
    assert_eq!(changed(&looks_and_sounds, &names, 4), None);
    let faster_fall = |player: &mut EntityTypeDescriptor| {
        player.movement.as_mut().unwrap().fall.terminal_velocity += 1.0;
    };
    assert_eq!(changed(&faster_fall, &names, 4), movement);
    let no_fire = |player: &mut EntityTypeDescriptor| {
        let states = &mut player.life_states.as_mut().unwrap().states;
        states.get_mut("down").unwrap().fire = false;
    };
    assert_eq!(changed(&no_fire, &names, 4), life_states);
    assert_eq!(changed(&|_| {}, &names, 5), life_states);
    assert_eq!(changed(&|_| {}, &names[..2], 4), life_states);
}

// Regression: the host went on sending parts of a payload to a client that had
// refused the whole, and holds nothing to put them onto.
#[test]
fn a_client_that_refused_a_payload_holds_the_hosts_tuning_from_the_next_change_on() {
    let mut bad = full_payload();
    bad.environment.status_names = vec!["burning".into(); 2];
    let mut falling = bad.clone();
    falling.environment.level_gravity -= 1.0;
    let mut good = full_payload();
    good.environment.level_gravity -= 2.0;

    for joins_well in [false, true] {
        let mut sent = SentTuning::default();
        let (mut held, mut generation) = (None, 0);
        let mut tables = LifeStateTables::default();
        let mut tick = 100;
        // Whether the client took what the host sent, if it sent anything.
        let mut send = |held: &mut Option<Box<TuningPayload>>, payload: &TuningPayload| {
            tick += 1;
            let message = tuning_control_if_changed(&mut sent, CLIENT, payload.clone(), tick)?;
            let Ok(ServerControlMessage::Tuning(bytes)) = wire::decode(&message) else {
                panic!("a tuning message");
            };
            let took = replace_client_tuning(held, &mut generation, &bytes, &mut tables, None);
            Some(took.is_ok())
        };
        if joins_well {
            assert_eq!(send(&mut held, &full_payload()), Some(true));
        }
        assert_eq!(send(&mut held, &bad), Some(false));
        assert_eq!(send(&mut held, &bad), None, "no change, nothing to send");
        assert_eq!(send(&mut held, &falling), Some(false));
        assert_eq!(send(&mut held, &good), Some(true));
        assert_eq!(held.as_deref(), Some(&good));
        // And from here on, parts do again.
        good.environment.level_gravity -= 1.0;
        assert_eq!(send(&mut held, &good), Some(true));
        assert_eq!(held.as_deref(), Some(&good));
    }
}
