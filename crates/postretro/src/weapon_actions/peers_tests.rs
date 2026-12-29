// Other machines' pawns as the driver steps them: what a steady frame costs, and what
// it keeps of a pawn that goes.
// See: context/lib/entity_model.md §7b

use glam::Vec3;
use postretro_entities::{EntityId, Transform};
use postretro_foundation::{PlayerMovementComponent, ReloadStyle, WeaponClipAction as Action};
use postretro_level_loader::{CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld};
use postretro_model::fade_store::{FadeOwner, FadePoseStore};
use postretro_net::wire::{WireWeaponAction, WireWeaponActionKind};
use postretro_visibility::VisibleCells;

use super::machine_test_fixtures::{MachineRig, STATES, TICK, reloading, weapon};
use crate::alloc_probe::AllocSnapshot;
use crate::model_glow::ModelGlow;
use crate::netcode::{PawnWeaponTimeline, PresentedPawnWeapon};
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::scripting_systems::mesh_render::MeshRenderCollector;

struct Peer {
    rig: MachineRig,
    pawn: EntityId,
    timeline: PawnWeaponTimeline,
}

impl Peer {
    fn new() -> Self {
        Self::with_clips(&Action::ALL)
    }

    /// Its rifle has clips for `actions` alone.
    fn with_clips(actions: &[Action]) -> Self {
        let rig = MachineRig::new(vec![weapon("rifle", actions, |weapon| {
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
            .observe(stamp, stamp - 2, Some("rifle"), 0, Some(action));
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
    peer.timeline.observe(100, 98, Some("rifle"), 0, None);
    peer.frame(100.0, true);
    peer.reload(110);
    peer.frame(111.0, true);
    let probe = AllocSnapshot::arm();
    // Its first mark ahead is 27 ticks in.
    for tick in 112..136 {
        // News that changes nothing comes with each one.
        let running = peer.timeline.in_hand().unwrap().action;
        peer.timeline
            .observe(tick, tick - 1, Some("rifle"), 0, running);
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
    peer.timeline.observe(100, 98, Some("rifle"), 0, None);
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
    peer.timeline.observe(100, 98, Some("rifle"), 0, None);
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
        peer.timeline.observe(100, 98, Some("rifle"), 0, None);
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

/// Two cells, on either side of a wall at `x = 0`. The second is behind it.
fn walled_world() -> LevelWorld {
    let cell = |bounds_min, bounds_max| CellData {
        bounds_min,
        bounds_max,
        face_start: 0,
        face_count: 0,
        portal_ref_start: 0,
        portal_ref_count: 0,
        is_solid: false,
        is_exterior: false,
        is_drawable: false,
    };
    LevelWorld::new_visibility_only(
        vec![
            cell(Vec3::new(0.0, -100.0, -100.0), Vec3::splat(100.0)),
            cell(Vec3::splat(-100.0), Vec3::new(0.0, 100.0, 100.0)),
        ],
        Vec::new(),
        CellLocatorChild::Node(0),
        vec![CellLocatorNodeData {
            plane_normal: Vec3::X,
            plane_distance: 0.0,
            front: CellLocatorChild::Cell(0),
            back: CellLocatorChild::Cell(1),
        }],
        Vec::new(),
        false,
    )
    .unwrap()
}

/// Four pawns do the same, through the collection that decides which of them is posed.
/// One far off is posed on every frame its clip moves, and so on each that passes a
/// mark. It is thinned at rest, and while a clip that ran out holds its last pose.
#[test]
fn a_body_out_of_sight_sounds_like_one_in_view() {
    const FIRST: u32 = 100;
    const FRAMES: u32 = 140;
    let world = walled_world();
    let visible = VisibleCells::Culled(vec![0]);
    let camera = Vec3::X * 5.0;
    // A weapon that rests in a clip of its own would never leave its body still.
    let mut peer = Peer::with_clips(&[Action::Reload]);
    // Ahead of the camera, behind it, past the wall, and far off.
    let pawns = [10.0, 2.0, -5.0, 90.0].map(|x| {
        let pawn = peer.rig.spawn_pawn();
        let mut registry = peer.rig.ctx.registry.borrow_mut();
        let mut at = *registry.get_component::<Transform>(pawn).unwrap();
        at.position.x = x;
        registry.set_component(pawn, at).unwrap();
        pawn
    });
    let mut collector = MeshRenderCollector::new();
    let mut fades = FadePoseStore::default();
    let mut heard: [Vec<(u32, String)>; 4] = Default::default();
    // The frames each was collected on, and those it was posed afresh on.
    let mut drawn = [(0, 0); 4];
    // The same of the far one's, where its clip stood still: at rest, and held.
    let mut still = [(0, 0); 2];
    let mut before = None;
    peer.timeline
        .observe(FIRST, FIRST - 2, Some("rifle"), 0, None);
    for tick in FIRST..FIRST + FRAMES {
        match tick {
            110 => peer.reload(110),
            // It ran out ten ticks ago.
            210 => peer.timeline.observe(210, 209, Some("rifle"), 0, None),
            _ => {}
        }
        peer.timeline.present(Some(f64::from(tick)));
        let presented = pawns.map(|pawn| PresentedPawnWeapon {
            own: false,
            pawn,
            class: "player",
            timeline: &peer.timeline,
        });
        let content = peer.rig.ctx.data_registry.borrow();
        let clock = peer.rig.clock(0.0);
        let models = &peer.rig.store;
        let actions = &mut peer.rig.actions;
        actions.advance_peers(presented.into_iter(), &content, models, TICK);
        for body in actions.drain_body_sounds() {
            let at = pawns.iter().position(|pawn| *pawn == body.pawn).unwrap();
            heard[at].push((tick, body.sound));
        }
        let mut registry = peer.rig.ctx.registry.borrow_mut();
        actions.present(&mut registry, &content, models, None, false, clock);
        collector.collect_with_mirror(
            &registry,
            &world,
            &visible,
            None,
            0.0,
            f64::from(tick) * f64::from(TICK),
            &MeshClipTables::new(),
            camera,
            models,
            &mut fades,
            &ModelGlow::default(),
        );
        fades.end_collection();
        drop((registry, content));
        let mut far_posed = false;
        for (pawn, (collected, posed)) in pawns.iter().zip(&mut drawn) {
            let owner = FadeOwner::Entity(pawn.to_raw());
            let mut instances = collector.instances().iter();
            if let Some(body) = instances.find(|instance| instance.fade_owner == owner) {
                *collected += 1;
                *posed += u32::from(body.resample);
                far_posed = body.resample;
            }
        }
        let shown = peer.rig.layer_on(pawns[3]).blend();
        if before.replace(shown) == Some(shown) {
            let (frames, posed) = &mut still[usize::from(shown.is_some())];
            *frames += 1;
            *posed += u32::from(far_posed);
        } else {
            assert!(far_posed, "its clip moved at {tick}");
        }
    }

    let [ahead, behind, walled, (far, _)] = drawn;
    assert_eq!([ahead, behind], [(FRAMES, FRAMES); 2]);
    assert_eq!(walled, (0, 0));
    assert_eq!(far, FRAMES);
    for (frames, posed) in still {
        assert!(frames >= 8 && posed * 2 < frames, "{posed} of {frames}");
    }

    let marks = ["reload_start", "reload_early", "reload_late", "reload_end"];
    let sounds: Vec<_> = heard[0].iter().map(|(_, sound)| sound.as_str()).collect();
    assert_eq!(sounds, marks);
    let [ahead, others @ ..] = heard;
    assert_eq!(others, [ahead.clone(), ahead.clone(), ahead]);
}
