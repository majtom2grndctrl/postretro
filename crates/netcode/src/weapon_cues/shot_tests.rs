// What a frozen cue says of its shot, and of a struck body with no entity here.
// See: context/lib/networking.md §Presentation events vs. replicated state

use postretro_foundation::ActivationLane;
use postretro_test_log_capture::LogCapture;

use super::*;

const ORIGIN: Vec3 = Vec3::new(1.0, 2.0, 3.0);

fn frozen(kind: WeaponCueKind, hit: ContactHit, shot: CueShot<'_>) -> Option<WeaponCue> {
    let contact = ImpactContact {
        hit,
        ..ImpactContact::new(Vec3::ZERO, Vec3::Z, None)
    };
    freeze_observer_weapon_cue(
        ShotId {
            pawn: 1,
            start_tick: 1,
            lane: ActivationLane::Primary,
            ordinal: 0,
        },
        NetworkId(1),
        kind,
        None,
        Some("fire"),
        None,
        shot,
        &Emitter::Contacts(vec![contact]),
        &NetworkIdAllocator::new(),
        0,
        None,
        Vec::new(),
    )
}

#[test]
fn a_cue_names_its_shot_and_only_an_impact_says_where_it_came_from() {
    let shot = CueShot {
        weapon: Some("rifle"),
        damage_type: Some("shock"),
        origin: Some(ORIGIN),
    };
    for kind in [WeaponCueKind::Activate, WeaponCueKind::Impact] {
        let cue = frozen(kind, ContactHit::World, shot).expect("a valid cue");
        assert_eq!(cue.weapon.as_deref(), Some("rifle"));
        assert_eq!(cue.damage_type.as_deref(), Some("shock"));
        let expected = (kind == WeaponCueKind::Impact).then_some(ORIGIN.to_array());
        assert_eq!(cue.origin, expected);
    }
    let nowhere = CueShot {
        origin: Some(Vec3::NAN),
        ..shot
    };
    let cue = frozen(WeaponCueKind::Impact, ContactHit::World, nowhere).expect("a valid cue");
    assert_eq!(cue.origin, None);
}

#[test]
fn a_name_the_wire_refuses_is_left_out_alone_with_one_warning() {
    let logs = LogCapture::start();
    // Its own name, so no other test has warned of it.
    let long = "shot-tests-".repeat(wire::MAX_WEAPON_CUE_NAME_BYTES);
    let shot = CueShot {
        weapon: Some(&long),
        damage_type: Some("shock"),
        origin: Some(ORIGIN),
    };
    for _ in 0..2 {
        let cue = frozen(WeaponCueKind::Impact, ContactHit::World, shot).expect("the cue goes");
        assert_eq!(cue.weapon, None);
        assert_eq!(cue.damage_type.as_deref(), Some("shock"));
        assert_eq!(cue.origin, Some(ORIGIN.to_array()));
        assert_eq!(cue.sound.as_deref(), Some("fire"));
    }
    let warned = logs
        .records()
        .iter()
        .filter(|record| {
            record.level == log::Level::Warn && record.message.contains("leave out a weapon name")
        })
        .count();
    assert_eq!(warned, 1);
}

#[test]
fn a_cue_carries_the_id_of_a_struck_body_the_host_has_removed() {
    let shot = CueShot::default();
    let cue = frozen(WeaponCueKind::Impact, ContactHit::AbsentBody(30), shot).unwrap();
    let WeaponCueAnchor::Contacts(contacts) = cue.anchor else {
        panic!("a contact cue");
    };
    assert_eq!(contacts[0].target, Some(NetworkId(30)));
}
