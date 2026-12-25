// Other machines' pawns as the driver steps them: what a steady frame costs, and what
// it keeps of a pawn that goes.
// See: context/lib/entity_model.md §7b

use postretro_entities::EntityId;
use postretro_foundation::{PlayerMovementComponent, ReloadStyle, WeaponClipAction as Action};
use postretro_net::wire::{WireWeaponAction, WireWeaponActionKind};

use super::machine_test_fixtures::{MachineRig, STATES, TICK, reloading, weapon};
use crate::alloc_probe::AllocSnapshot;
use crate::netcode::{PawnWeaponTimeline, PresentedPawnWeapon};

struct Peer {
    rig: MachineRig,
    pawn: EntityId,
    timeline: PawnWeaponTimeline,
}

impl Peer {
    fn new() -> Self {
        let rig = MachineRig::new(vec![weapon("rifle", &Action::ALL, |weapon| {
            weapon.resource = reloading(ReloadStyle::Magazine, 1500);
        })]);
        let pawn = rig.spawn_pawn();
        Self {
            rig,
            pawn,
            timeline: PawnWeaponTimeline::default(),
        }
    }

    fn reload(&mut self, stamp: u32) {
        let action = WireWeaponAction {
            kind: WireWeaponActionKind::Reload,
            start_tick: stamp,
            duration_ms: 1500,
        };
        self.timeline
            .observe(stamp, stamp - 2, Some("rifle"), Some(action));
    }

    /// One frame at `tick`; returns the number of sounds.
    fn frame(&mut self, tick: f64, here: bool) -> usize {
        self.timeline.present(Some(tick));
        let presented = PresentedPawnWeapon {
            own: false,
            pawn: self.pawn,
            class: "player",
            timeline: &self.timeline,
        };
        let content = self.rig.ctx.data_registry.borrow();
        let clock = self.rig.clock(0.0);
        let actions = &mut self.rig.actions;
        let pawns = here.then_some(presented).into_iter();
        actions.advance_peers(pawns, &content, &self.rig.store, TICK);
        let sounds = actions.drain_body_sounds().count();
        let mut registry = self.rig.ctx.registry.borrow_mut();
        actions.present(&mut registry, &content, &self.rig.store, None, false, clock);
        sounds
    }
}

#[test]
fn a_steady_frame_of_another_pawn_allocates_nothing() {
    let mut peer = Peer::new();
    peer.timeline.observe(100, 98, Some("rifle"), None);
    peer.frame(100.0, true);
    peer.reload(110);
    peer.frame(111.0, true);
    let probe = AllocSnapshot::arm();
    // Its first mark ahead is 27 ticks in.
    for tick in 112..136 {
        // News that changes nothing comes with each one.
        let running = peer.timeline.in_hand().unwrap().action;
        peer.timeline
            .observe(tick, tick - 1, Some("rifle"), running);
        peer.frame(f64::from(tick), true);
    }
    assert_eq!(probe.allocs_since(), 0);
    let shown = peer.rig.layer_on(peer.pawn).blend().unwrap().to().unwrap();
    assert!(
        (shown.time - 25.0 / 90.0).abs() < 1.0e-3,
        "it reloads all along"
    );
}

/// Nothing of a pawn outlives its going, so one that comes back is seen afresh.
#[test]
fn a_pawn_that_goes_and_returns_is_first_seen_again() {
    let mut peer = Peer::new();
    peer.timeline.observe(100, 98, Some("rifle"), None);
    peer.frame(100.0, true);
    peer.reload(110);
    assert_eq!(peer.frame(110.0, true), 1, "its start sounds");
    peer.rig.actions.hold_shot(peer.pawn, 130);
    peer.frame(112.0, false);

    peer.timeline = PawnWeaponTimeline::default();
    peer.reload(110);
    assert_eq!(
        peer.frame(131.0, true),
        0,
        "what it passed is not told again"
    );
    let layer = peer.rig.layer_on(peer.pawn).blend().unwrap();
    assert_eq!(layer.weight(), 1.0, "nor does it fade in");
    let shown = layer.to().unwrap();
    assert!(
        (shown.time - 21.0 / 90.0).abs() < 1.0e-3,
        "nor its shot kept"
    );
}

/// A client's copy of a pawn has no movement, and can stay in the level when the host
/// stops telling of it.
#[test]
fn a_body_no_longer_presented_drops_its_clip() {
    let mut peer = Peer::new();
    let removed =
        (peer.rig.ctx.registry.borrow_mut()).remove_component::<PlayerMovementComponent>(peer.pawn);
    removed.unwrap();
    peer.timeline.observe(100, 98, Some("rifle"), None);
    peer.frame(100.0, true);
    peer.reload(110);
    peer.frame(112.0, true);
    assert!(peer.rig.layer_on(peer.pawn).blend().is_some());
    peer.frame(113.0, false);
    assert_eq!(peer.rig.layer_on(peer.pawn).blend(), None);
}

/// A shot orders by the tick it was fired on, whenever the cue of it comes.
#[test]
fn a_shot_ends_only_what_began_before_it() {
    let shown_after = |shot: u32| {
        let mut peer = Peer::new();
        peer.timeline.observe(100, 98, Some("rifle"), None);
        peer.frame(100.0, true);
        peer.reload(110);
        peer.frame(114.0, true);
        peer.rig.actions.hear_shot(peer.pawn, shot);
        [115.0, 120.0].map(|tick| {
            peer.frame(tick, true);
            let shown = peer.rig.layer_on(peer.pawn).blend().unwrap().to().unwrap();
            STATES[shown.clip_index - 1].1
        })
    };
    assert_eq!(shown_after(108), [Action::Reload; 2], "one from before it");
    assert_eq!(
        shown_after(110),
        [Action::Reload; 2],
        "one from its own tick"
    );
    assert_eq!(shown_after(112), [Action::Fire; 2], "a later one, for good");
}
