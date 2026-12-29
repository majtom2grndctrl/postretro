// What the host and another client hear of a joined client's swing.

use super::super::switch_timing::speed_fixture::{SpeedJoin, equip};
use super::*;
use wire::WeaponCueKind::{Activate, Impact};

const START: u32 = 120;

/// Two strikes, each a 60 degree arc open for 250 ms.
fn two_sweeps() -> WeaponDescriptor {
    let sweep = |name: &str| {
        json!({
            "kind": "strike", "name": name, "arc": 60, "swingMs": 400,
            "window": { "startMs": 0, "endMs": 250 },
            "chain": { "startMs": 300, "endMs": 900 },
        })
    };
    blade(json!({
        "trigger": "press", "recoveryMs": 300,
        "sounds": { "fire": "swing", "impact": "cut" },
        "steps": [sweep("one"), sweep("two")],
    }))
}

#[test]
fn conditioned_melee_cues_come_once_per_strike_and_once_per_ticks_contacts() {
    for link in links() {
        let join = SpeedJoin {
            edit: Some(|kinds| arm(kinds, "switch-origin", two_sweeps())),
            ..Default::default()
        };
        let mut fixture = Fixture::with_switch_stat_join([equip(0, 0); 4], link, join);
        fixture.weapon_cues = Some(Default::default());
        let stands = {
            let registry = fixture.host.borrow();
            let pawn = fixture.host_actors.pawn;
            registry.get_component::<Transform>(pawn).unwrap().position
        };
        // Two met on the first tick, and one more as each swing turns.
        for bearing in [-10.0, 10.0, 50.0] {
            let body = stands + at(bearing, 1.5);
            fixture.add_body(body, body);
        }
        fixture.idle(90, START - 90);
        let mut host_fires = Vec::new();
        let mut heard = Vec::new();
        for offset in 0..260 {
            // The second strike turns back to face the bodies as it starts.
            let turned_for = if offset < 20 { offset } else { offset - 20 };
            let command = if [0, 20].contains(&offset) {
                press()
            } else {
                neutral()
            };
            let yaw = 10.0 * turned_for.min(4) as f32;
            fixture.step(START + offset, turned(command, yaw));
            let fires = fixture.weapon_events.iter();
            host_fires.extend(
                fires
                    .filter(|event| event.address == "activate")
                    .map(|event| event.sounds.as_ref().unwrap().fire.clone().unwrap()),
            );
            let observer = &mut fixture.switch_receive.as_mut().unwrap().observer;
            for bytes in observer.client.drain_input() {
                if let wire::ServerMessage::WeaponCues(message) = wire::decode(&bytes).unwrap() {
                    let cues = message.cues.into_iter();
                    heard.extend(cues.map(|cue| (cue.kind, cue.sound)));
                }
            }
        }
        let declared: Vec<_> = fixture
            .melee
            .declared
            .iter()
            .map(|made| (made.client_tick - START, made.records.len()))
            .collect();
        assert_eq!(declared, [(0, 2), (2, 1), (20, 2), (22, 1)]);
        assert_eq!(host_fires, ["swing"; 2]);
        let cuts: Vec<_> = fixture
            .melee
            .host_impacts
            .iter()
            .map(|(_, impact)| impact.sounds.as_ref().unwrap().impact.clone().unwrap())
            .collect();
        assert_eq!(cuts, ["cut"; 4]);
        for (kind, sound, times) in [(Activate, "swing", 2), (Impact, "cut", 4)] {
            let of_kind: Vec<_> = heard.iter().filter(|(heard, _)| *heard == kind).collect();
            assert_eq!(of_kind.len(), times, "{kind:?}");
            assert!(
                of_kind
                    .iter()
                    .all(|(_, heard)| heard.as_deref() == Some(sound))
            );
        }
    }
}
