// Tests: when each weapon change and action of another player's pawn is drawn, and
// which weapon a cue's shot is told to have left.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use postretro_net::wire::{WireCharge, WireWeaponAction, WireWeaponActionKind};

use super::{HISTORY_TICKS, MAX_STATES, PawnWeaponTimeline};

fn action(kind: WireWeaponActionKind, start_tick: u32) -> Option<WireWeaponAction> {
    Some(WireWeaponAction {
        kind,
        start_tick,
        duration_ms: 500,
    })
}

fn put_away(start_tick: u32) -> Option<WireWeaponAction> {
    action(WireWeaponActionKind::PutAway, start_tick)
}

fn draw(start_tick: u32) -> Option<WireWeaponAction> {
    action(WireWeaponActionKind::Draw, start_tick)
}

fn charge(start_tick: u32) -> Option<WireWeaponAction> {
    let kind = WireWeaponActionKind::Charge(WireCharge { lane: 0, mode: 0 });
    action(kind, start_tick)
}

/// What is in the hand once the timeline is drawn at `tick`, and the start of what
/// it does.
fn at(timeline: &mut PawnWeaponTimeline, tick: f64) -> (Option<String>, Option<u32>) {
    timeline.present(Some(tick));
    let state = timeline.in_hand().expect("the pawn was heard of");
    (
        state.weapon.as_deref().map(str::to_owned),
        state.action.map(|action| action.start_tick),
    )
}

fn held(weapon: &str, start: Option<u32>) -> (Option<String>, Option<u32>) {
    (Some(weapon.to_owned()), start)
}

#[test]
fn the_first_news_of_a_pawn_shows_at_once_and_later_news_waits() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, None);
    assert_eq!(at(&mut pawn, 95.0), held("rifle", None));

    pawn.observe(102, 100, Some("pistol"), 0, None);
    assert!(!pawn.present(Some(101.9)), "still ahead");
    assert_eq!(at(&mut pawn, 101.9), held("rifle", None));
    assert!(pawn.present(Some(102.0)), "another weapon is in the hand");
    assert_eq!(at(&mut pawn, 102.0), held("pistol", None));
}

/// With no clock yet, a pawn is drawn on the newest news of it, changed or not.
#[test]
fn before_a_clock_the_pawn_follows_the_news() {
    let mut pawn = PawnWeaponTimeline::default();
    for stamp in [100, 104, 102] {
        pawn.observe(stamp, 98, Some("rifle"), 0, put_away(99));
        pawn.present(None);
    }
    assert_eq!(pawn.tick(), 104.0);
    assert_eq!(at(&mut pawn, 97.0), held("rifle", Some(99)));
}

#[test]
fn a_draw_brings_its_weapon_on_its_own_start_not_on_its_stamp() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, put_away(99));
    // The snapshots between were lost.
    pawn.observe(120, 100, Some("pistol"), 0, draw(111));
    assert_eq!(at(&mut pawn, 110.9), held("rifle", Some(99)));
    assert_eq!(at(&mut pawn, 111.0), held("pistol", Some(111)));
}

#[test]
fn two_changes_inside_one_delay_are_drawn_in_order() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, None);
    pawn.present(Some(94.0));
    pawn.observe(102, 100, None, 0, None);
    pawn.observe(104, 102, Some("pistol"), 0, None);
    pawn.observe(106, 104, Some("rifle"), 0, None);
    let drawn: Vec<_> = (100..=106).map(|t| at(&mut pawn, f64::from(t)).0).collect();
    let rifle = Some("rifle".to_owned());
    let pistol = Some("pistol".to_owned());
    assert_eq!(
        drawn,
        [
            rifle.clone(),
            rifle.clone(),
            None,
            None,
            pistol.clone(),
            pistol,
            rifle
        ]
    );
}

#[test]
fn one_frame_that_passes_two_changes_reports_both_in_order() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, None);
    pawn.present(Some(100.0));
    pawn.observe(102, 100, Some("rifle"), 0, put_away(101));
    pawn.observe(104, 102, Some("pistol"), 0, draw(103));
    pawn.present(Some(110.0));
    let reached: Vec<_> = pawn.reached().map(|state| state.tick).collect();
    assert_eq!(reached, [101, 103]);
    pawn.present(Some(111.0));
    assert_eq!(pawn.reached().count(), 0, "each is reported once");
}

#[test]
fn a_clock_that_steps_back_takes_no_change_back() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, None);
    pawn.observe(102, 100, Some("pistol"), 0, None);
    pawn.present(Some(103.0));
    assert!(!pawn.present(Some(99.0)));
    assert_eq!(pawn.in_hand().unwrap().weapon.as_deref(), Some("pistol"));
    assert!(!pawn.present(Some(103.0)));
    assert_eq!(pawn.reached().count(), 0);
}

#[test]
fn an_uncovered_action_shows_on_its_stamp_and_does_not_begin() {
    let mut pawn = PawnWeaponTimeline::default();
    let reload = action(WireWeaponActionKind::Reload, 80);
    pawn.observe(80, 78, Some("rifle"), 0, reload);
    pawn.observe(90, 88, Some("rifle"), 0, put_away(89));
    pawn.observe(94, 92, Some("rifle"), 0, reload);
    assert_eq!(at(&mut pawn, 93.9), held("rifle", Some(89)));
    assert_eq!(at(&mut pawn, 94.0), held("rifle", Some(80)));
    assert!(!pawn.in_hand().unwrap().begins_its_action());
}

#[test]
fn a_shot_is_told_from_the_weapon_that_was_in_the_hand() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, None);
    assert_eq!(pawn.weapon_that_fired(99), None, "older than the pawn");
    assert_eq!(pawn.weapon_that_fired(100), Some("rifle"));

    // The repoint names its own tick, so the news lost before it costs nothing.
    pawn.observe(110, 100, Some("pistol"), 0, draw(107));
    assert_eq!(pawn.weapon_that_fired(106), Some("rifle"));
    assert_eq!(pawn.weapon_that_fired(107), Some("pistol"));

    // No draw: somewhere in the four ticks, and the cue does not say which side.
    pawn.observe(114, 110, Some("rifle"), 0, None);
    assert_eq!(pawn.weapon_that_fired(110), Some("pistol"));
    assert_eq!(pawn.weapon_that_fired(112), None);
    assert_eq!(pawn.weapon_that_fired(114), Some("rifle"));
}

#[test]
fn a_weapon_being_put_away_fires_nothing() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, put_away(100));
    pawn.present(Some(94.0));
    assert_eq!(
        pawn.weapon_that_fired(103),
        None,
        "whatever comes next fired, and its news has yet to arrive"
    );
    pawn.observe(104, 102, Some("pistol"), 0, None);
    assert_eq!(pawn.weapon_that_fired(103), Some("pistol"));
}

// The shot leaves on the tick the charge ends, and its cue can beat the news of that.
#[test]
fn a_charged_shot_is_told_from_the_weapon_that_charged() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, None);
    // The switch to the pistol was lost: only a draw would tell when it was in hand.
    pawn.observe(112, 100, Some("pistol"), 0, charge(108));
    assert_eq!(pawn.weapon_that_fired(100), Some("rifle"));
    assert_eq!(pawn.weapon_that_fired(105), None);
    assert_eq!(
        pawn.weapon_that_fired(150),
        Some("pistol"),
        "still charging"
    );
    pawn.observe(152, 150, Some("pistol"), 0, None);
    for released in [150, 151, 152, 160] {
        assert_eq!(pawn.weapon_that_fired(released), Some("pistol"));
    }
}

#[test]
fn a_charge_is_drawn_from_its_own_start_and_is_no_reload() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("rifle"), 0, None);
    pawn.observe(104, 102, Some("rifle"), 0, charge(103));
    assert_eq!(at(&mut pawn, 102.9), held("rifle", None));
    assert_eq!(at(&mut pawn, 103.0), held("rifle", Some(103)));
    assert!(pawn.in_hand().unwrap().begins_its_action());
    assert_eq!(pawn.reload(), None);
}

#[test]
fn the_history_is_bounded_and_drawn_states_age_out() {
    let mut pawn = PawnWeaponTimeline::default();
    for change in 0..200_u32 {
        let weapon = if change.is_multiple_of(2) {
            "rifle"
        } else {
            "pistol"
        };
        pawn.observe(100 + change, 99 + change, Some(weapon), 0, None);
    }
    assert_eq!(pawn.states.len(), MAX_STATES);
    assert!(
        pawn.present(Some(0.0)),
        "the oldest kept still counts as first news"
    );
    pawn.present(Some(299.0));
    pawn.present(Some(300.0 + HISTORY_TICKS));
    assert_eq!(pawn.states.len(), 1);
    assert_eq!(pawn.in_hand().unwrap().tick, 299);
}

// A mode belongs to the weapon it was heard with, so both change on one drawn tick.
#[test]
fn a_weapon_and_the_mode_it_applies_are_drawn_from_the_same_tick() {
    let mut pawn = PawnWeaponTimeline::default();
    let mode = |pawn: &mut PawnWeaponTimeline, tick: f64| {
        pawn.present(Some(tick));
        let state = pawn.in_hand().unwrap();
        (state.weapon.as_deref().map(str::to_owned), state.mode)
    };
    pawn.observe(100, 98, Some("blade"), 2, None);
    pawn.observe(104, 102, Some("axe"), 1, draw(103));
    pawn.observe(110, 108, Some("blade"), 2, draw(109));
    let of = |weapon: &str, mode| (Some(weapon.to_owned()), mode);
    assert_eq!(mode(&mut pawn, 102.9), of("blade", 2));
    assert_eq!(mode(&mut pawn, 103.0), of("axe", 1));
    assert_eq!(mode(&mut pawn, 108.9), of("axe", 1));
    assert_eq!(mode(&mut pawn, 109.0), of("blade", 2));
}

#[test]
fn a_change_of_mode_alone_is_drawn_on_its_stamp_and_is_no_change_of_weapon() {
    let mut pawn = PawnWeaponTimeline::default();
    pawn.observe(100, 98, Some("blade"), 1, None);
    pawn.present(Some(100.0));
    pawn.observe(104, 102, Some("blade"), 2, None);
    pawn.present(Some(103.9));
    assert_eq!(pawn.in_hand().unwrap().mode, 1);
    assert!(!pawn.present(Some(104.0)), "nothing to mount");
    assert_eq!(pawn.in_hand().unwrap().mode, 2);
}
