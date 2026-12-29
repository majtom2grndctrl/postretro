// A swing cut short, and contacts declared after it ended.
// Pinned orderings P15 and P16.

use super::*;

/// Something that ends the swing, or does not, between two ticks.
type Change = fn(&mut Rig);

fn lose_weapon(rig: &mut Rig) {
    rig.f.registry.despawn(rig.f.weapon).unwrap();
}

#[test]
fn a_window_closes_at_the_tick_its_weapon_stopped_running_the_swing() {
    let cases: [(&str, Change, u32); 5] = [
        ("no weapon", lose_weapon, FIRST + 1),
        (
            "an idle weapon",
            |rig| rig.set_weapon_state(WieldableState::Idle),
            FIRST + 1,
        ),
        (
            "a later swing",
            |rig| rig.run_strike(FIRST + 2, ActivationLane::Primary),
            FIRST + 1,
        ),
        (
            "the other action",
            |rig| rig.run_strike(rig.f.shot_id.start_tick, ActivationLane::Secondary),
            FIRST + 1,
        ),
        ("the same swing", |_| {}, LAST),
    ];
    for (what, change, last) in cases {
        let mut rig = Rig::new();
        rig.play_to(FIRST + 1);
        change(&mut rig);
        rig.step();
        assert_eq!(rig.window(), (FIRST, last), "{what}");
        rig.play_to(LAST);
        assert_eq!(rig.window(), (FIRST, last), "{what}, for good");
        assert!(rig.shot_is_open(), "{what}");
    }
}

#[test]
fn a_swing_cut_before_its_window_opens_on_no_tick() {
    let mut rig = Rig::new();
    let target = rig.f.target;
    rig.play_to(FIRST - 3);
    rig.set_weapon_state(WieldableState::Idle);
    for tick in FIRST - 4..=LAST {
        rig.declare(tick, vec![rig.target_contact(at(3.5, 0.0))]);
    }
    rig.play_to(LAST);
    assert_eq!(rig.hurt(target), 0.0);
    assert_eq!(rig.settled().verdicts, [false], "one verdict for them all");
}

// A strike with nothing after its window ends as the window does.
#[test]
fn a_window_the_stream_has_reached_stands_when_the_weapon_goes() {
    for gone_after in [LAST - 1, LAST] {
        let mut rig = Rig::new();
        rig.play_to(gone_after);
        lose_weapon(&mut rig);
        rig.step();
        assert_eq!(rig.window(), (FIRST, LAST), "gone after {gone_after}");
        rig.declare(LAST, vec![rig.target_contact(at(3.5, 0.0))]);
        rig.step();
        assert_eq!(rig.settled().verdicts, [true]);
    }
}

// The stream stalls, and the host holds the pawn on the tick it awaits.
#[test]
fn a_cut_while_the_stream_stalls_closes_the_window_ahead_of_the_awaited_tick() {
    let mut rig = Rig::new();
    let target = rig.f.target;
    rig.play_to(FIRST);
    rig.stall();
    rig.stall();
    assert!(rig.queues.has_reached(CLIENT, FIRST + 1));
    assert!(!rig.queues.has_reached(CLIENT, FIRST + 2), "fixture: held");
    rig.set_weapon_state(WieldableState::Idle);
    rig.stall();
    assert_eq!(rig.window(), (FIRST, FIRST + 1));

    rig.declare(FIRST + 2, vec![rig.target_contact(at(3.5, 0.0))]);
    rig.play_to(FIRST + 2);
    assert_eq!(rig.hurt(target), 0.0);
}

// Pinned ordering P15.
#[test]
fn a_cut_swing_lands_what_was_declared_before_the_cut_and_nothing_after() {
    let mut rig = Rig::new();
    let target = rig.f.target;
    let point = at(3.0, 20.0);
    let [before, after] = [(); 2].map(|()| rig.bystander(point));
    rig.declare(FIRST, vec![rig.target_contact(at(3.5, 0.0))]);
    rig.play_to(FIRST + 1);
    lose_weapon(&mut rig);
    rig.play_to(LAST);
    assert_eq!(rig.settled().policies, [target]);

    rig.declare(FIRST + 2, vec![rig.contact(after.1, point)]);
    rig.declare(
        FIRST + 1,
        vec![
            rig.contact(before.1, point),
            rig.target_contact(at(3.5, 0.0)),
        ],
    );
    rig.step();
    assert_eq!(rig.settled().policies, [before.0]);
    assert_eq!(rig.hurt(target), DAMAGE, "struck once, and stays struck");
    assert_eq!(rig.hurt(after.0), 0.0);
}

/// Declare a hit on `tick` as host tick `since + late` is judged.
fn declared_late(mut rig: Rig, since: u32, late: u32, tick: u32) -> bool {
    while rig.host_tick < since + late - 1 {
        rig.step();
    }
    rig.declare(tick, vec![rig.target_contact(at(3.5, 0.0))]);
    rig.step();
    assert_eq!(rig.host_tick, since + late);
    assert_eq!(rig.shot_is_open(), late <= MAX_OPEN_SHOT_AGE_TICKS);
    let target = rig.f.target;
    let landed = rig.hurt(target) > 0.0;
    assert_eq!(rig.push(target) != Vec3::ZERO, landed);
    let struck: Vec<_> = landed.then_some(target).into_iter().collect();
    assert_eq!(
        rig.settled(),
        Settled {
            verdicts: vec![landed],
            policies: struck.clone(),
            events: struck.iter().map(|&body| vec![body]).collect(),
            ..Settled::default()
        }
    );
    landed
}

// Pinned ordering P16. The shot ages from the window's last resolved tick, or
// from the cut.
#[test]
fn a_late_contact_lands_until_the_shot_has_aged_out() {
    const BUDGET: u32 = MAX_OPEN_SHOT_AGE_TICKS;
    for cut in [false, true] {
        let last = if cut { FIRST } else { LAST };
        for (late, tick, lands) in [
            (60, last, true),
            (60, last + 1, false),
            (60, FIRST - 1, false),
            (BUDGET, last, true),
            (BUDGET + 1, last, false),
        ] {
            let mut rig = Rig::new();
            if cut {
                rig.play_to(FIRST);
                rig.set_weapon_state(WieldableState::Idle);
                rig.step();
            } else {
                rig.play_to(LAST);
            }
            let closed = rig.host_tick;
            assert_eq!(
                declared_late(rig, closed, late, tick),
                lands,
                "cut {cut}, {late} ticks late, stamped {tick}"
            );
        }
    }
}
