// Another player's strikes and stances, from the record of them alone.
// See: context/lib/entity_model.md §7b

use postretro_entities::EntityId;
use postretro_net::wire::{
    QUICK_ACTIVATION_LANE, WireCharge, WireStrike, WireWeaponAction, WireWeaponActionKind,
};
use serde_json::json;

use super::machine_test_fixtures::TICK;
use super::melee_test_fixtures::*;
use crate::alloc_probe::AllocSnapshot;
use crate::netcode::{PawnWeaponTimeline, PresentedPawnWeapon};

const PRIMARY: u8 = 0;
const QUICK: u8 = QUICK_ACTIVATION_LANE;

fn strike(lane: u8, index: u8, mode: u8, start_tick: u32, ticks: u32) -> Option<WireWeaponAction> {
    Some(WireWeaponAction {
        kind: WireWeaponActionKind::Strike(WireStrike { lane, index, mode }),
        start_tick,
        duration_ms: ticks * 50 / 3,
    })
}

fn charge(lane: u8, start_tick: u32, ticks: u32) -> Option<WireWeaponAction> {
    Some(WireWeaponAction {
        kind: WireWeaponActionKind::Charge(WireCharge { lane, mode: 0 }),
        start_tick,
        duration_ms: ticks * 50 / 3,
    })
}

/// A pawn whose class carries a blade, an axe and a rifle, and a knife for quick melee.
struct Peer {
    rig: MeleeRig,
    pawn: EntityId,
    timeline: PawnWeaponTimeline,
}

impl Peer {
    fn new() -> Self {
        Self::with_rifle(rifle())
    }

    fn with_rifle(rifle: serde_json::Value) -> Self {
        let hand = [("blade", blade()), ("axe", axe()), ("rifle", rifle)];
        let rig = MeleeRig::new(&hand, Some(("knife", knife())));
        Self {
            pawn: rig.rig.spawn_pawn(),
            rig,
            timeline: PawnWeaponTimeline::default(),
        }
    }

    fn hear(&mut self, stamp: u32, weapon: &str, mode: u8, action: Option<WireWeaponAction>) {
        self.timeline
            .observe(stamp, stamp - 2, Some(weapon), mode, action);
    }

    fn frame(&mut self, tick: f64) -> Clip {
        self.timeline.present(Some(tick));
        let presented = PresentedPawnWeapon {
            own: false,
            pawn: self.pawn,
            class: "player",
            timeline: &self.timeline,
        };
        let rig = &mut self.rig.rig;
        let content = rig.ctx.data_registry.borrow();
        let clock = rig.clock(0.0);
        rig.actions
            .advance_peers([presented].into_iter(), &content, &rig.store, TICK);
        rig.actions.drain_body_sounds().count();
        let mut registry = rig.ctx.registry.borrow_mut();
        rig.actions
            .present(&mut registry, &content, &rig.store, None, false, clock);
        drop((registry, content));
        moving(&rig.layer_on(self.pawn))
    }

    fn clip(&mut self, tick: f64) -> &'static str {
        self.frame(tick).expect("a clip shows").0
    }
}

#[test]
fn a_recorded_strike_shows_its_clip_by_action_mode_and_place() {
    let shows = |weapon, action| {
        let mut peer = Peer::new();
        peer.hear(100, weapon, 1, None);
        peer.frame(100.0);
        peer.hear(110, weapon, 1, action);
        peer.frame(116.0)
    };
    for (weapon, index, mode, clip) in [
        ("blade", 0, 1, "slash"),
        ("blade", 1, 1, "chop"),
        ("blade", 0, 2, "rise"),
        ("axe", 0, 1, "cleave"),
        ("axe", 0, 2, "hack"),
        // A mode this content lacks, or none, swings the weapon's own.
        ("axe", 0, 9, "cleave"),
        ("axe", 0, 0, "cleave"),
    ] {
        let shown = shows(weapon, strike(PRIMARY, index, mode, 110, 24));
        assert!(at_tick(shown, clip, 6.0, 24), "{clip}: {shown:?}");
    }
    let unknown = shows("axe", strike(PRIMARY, 7, 1, 110, 24));
    assert_eq!(unknown.unwrap().0, "broad", "a strike this content lacks");
}

#[test]
fn a_mode_shows_with_the_weapon_it_was_recorded_beside() {
    let mut peer = Peer::new();
    peer.hear(100, "blade", 2, None);
    assert_eq!(peer.clip(100.0), "low");
    // Heard ten ticks before either is drawn.
    peer.hear(110, "axe", 1, None);
    peer.hear(116, "blade", 2, None);
    let drawn: Vec<_> = (101..=120).map(|tick| peer.clip(f64::from(tick))).collect();
    assert!(drawn[..9].iter().all(|clip| *clip == "low"), "{drawn:?}");
    assert!(
        drawn[9..15].iter().all(|clip| *clip == "broad"),
        "{drawn:?}"
    );
    assert!(drawn[15..].iter().all(|clip| *clip == "low"), "{drawn:?}");
    peer.hear(130, "blade", 7, None);
    assert_eq!(peer.clip(130.0), "blade_idle", "a mode this content lacks");
}

#[test]
fn a_change_of_mode_waits_for_the_strike_it_came_under() {
    let mut peer = Peer::new();
    peer.hear(100, "blade", 1, None);
    peer.frame(100.0);
    let slash = strike(PRIMARY, 0, 1, 110, 24);
    peer.hear(110, "blade", 1, slash);
    assert_eq!(peer.clip(112.0), "slash");
    peer.hear(114, "blade", 2, slash);
    let under = peer.frame(130.0);
    assert!(at_tick(under, "slash", 20.0, 24), "{under:?}");
    peer.hear(134, "blade", 2, None);
    assert_eq!(peer.clip(134.0), "low");
}

#[test]
fn a_quick_strike_plays_the_classes_quick_weapon_over_any_hand() {
    for hand in [Some("rifle"), None] {
        let mut peer = Peer::new();
        let stab = strike(QUICK, 0, 0, 110, STAB);
        peer.timeline.observe(100, 98, hand, 0, None);
        peer.frame(100.0);
        peer.timeline.observe(110, 108, hand, 0, stab);
        let shown = peer.frame(113.0);
        assert!(at_tick(shown, "stab", 3.0, STAB), "{hand:?}: {shown:?}");
        peer.timeline.observe(110 + STAB, 109 + STAB, hand, 0, None);
        let after = peer.frame(125.0).map(|(clip, _)| clip);
        assert_eq!(after, hand.map(|_| "rifle_rest"));
    }
}

/// What a body with `hand` in it shows of a quick melee, where the rifle names `quick`.
fn quick_clip_over(quick: serde_json::Value, hand: &str) -> &'static str {
    let mut peer = Peer::with_rifle(with(rifle(), |rifle| rifle["quickMelee"] = quick));
    peer.timeline.observe(100, 98, Some(hand), 0, None);
    peer.frame(100.0);
    let swing = strike(QUICK, 0, 0, 110, STAB);
    peer.timeline.observe(110, 108, Some(hand), 0, swing);
    peer.clip(113.0)
}

#[test]
fn a_quick_strike_plays_the_quick_weapon_the_one_in_hand_names() {
    assert_eq!(quick_clip_over(json!("axe"), "rifle"), "cleave");
    assert_eq!(
        quick_clip_over(json!("axe"), "blade"),
        "stab",
        "the class's"
    );
    // The host's content has one that this machine's lacks.
    assert_eq!(quick_clip_over(json!(false), "rifle"), "rifle_rest");
}

#[test]
fn a_recorded_charge_shows_its_clip_and_holds_its_last_frame_until_let_go() {
    let charged = with(rifle(), |rifle| {
        rifle["primary"]["charge"] = json!({
            "minMs": 100, "fullMs": 400, "body": { "state": "chop" },
        });
    });
    let mut peer = Peer::with_rifle(charged);
    peer.hear(100, "rifle", 0, None);
    peer.frame(100.0);
    let held = charge(PRIMARY, 110, 24);
    peer.hear(110, "rifle", 0, held);
    let drawing = peer.frame(116.0);
    assert!(at_tick(drawing, "chop", 6.0, 24), "{drawing:?}");
    peer.hear(150, "rifle", 0, held);
    let full = peer.frame(170.0);
    assert!(at_tick(full, "chop", 1.0, 1), "{full:?}");
    peer.hear(172, "rifle", 0, None);
    assert_eq!(peer.clip(172.0), "rifle_rest");
}

// Regression: the slash held its last frame for as long as the charge was held, and on
// after one let go too soon.
#[test]
fn a_recorded_charge_with_no_clip_lets_the_swing_it_began_under_run_out() {
    // The record has the charge only once the strike is over, and may bring it late.
    let over = 110 + SLASH;
    for news in [over, over + 3] {
        let mut peer = Peer::new();
        peer.hear(100, "blade", 0, None);
        peer.frame(100.0);
        peer.hear(110, "blade", 0, strike(PRIMARY, 0, 0, 110, SLASH));
        assert_eq!(peer.clip(f64::from(over - 1)), "slash");
        peer.hear(news, "blade", 0, charge(PRIMARY, 125, 24));
        for tick in news + 1..news + 20 {
            assert_eq!(peer.clip(f64::from(tick)), "blade_idle", "{tick}");
        }
        peer.hear(news + 20, "blade", 0, None);
        assert_eq!(peer.clip(f64::from(news + 21)), "blade_idle");
    }
}

#[test]
fn a_shot_heard_of_a_melee_weapon_plays_no_fire() {
    let mut peer = Peer::new();
    peer.hear(100, "blade", 1, None);
    peer.frame(100.0);
    peer.rig.rig.actions.hear_shot(peer.pawn, 104);
    assert_eq!(peer.clip(105.0), "high");
}

#[test]
fn frames_of_a_swing_allocate_nothing() {
    for (lane, weapon, clip) in [(PRIMARY, "blade", "slash"), (QUICK, "rifle", "stab")] {
        let mut peer = Peer::new();
        peer.hear(100, weapon, 0, None);
        peer.frame(100.0);
        let swing = strike(lane, 0, 0, 110, 60);
        peer.hear(110, weapon, 0, swing);
        peer.frame(111.0);
        let probe = AllocSnapshot::arm();
        for tick in 112..140 {
            // News that changes nothing comes with each one.
            peer.timeline
                .observe(tick, tick - 1, Some(weapon), 0, swing);
            peer.frame(f64::from(tick));
        }
        assert_eq!(probe.allocs_since(), 0, "{clip}");
        let shown = peer.frame(140.0);
        assert!(at_tick(shown, clip, 30.0, 60), "{shown:?}");
    }
}
