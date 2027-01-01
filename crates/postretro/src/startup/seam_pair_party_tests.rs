//! A host and a guest through the dev seam pairs, there and back: the real maps
//! with their doors, buttons, platform and scripts, and no renderer. The guest's
//! own engine follows what the host tells it.
//!
//! On demand, with the pairs baked beside their maps
//! (`content/dev/maps/airlock-seam.README.md` and its like):
//!
//! ```text
//! cargo test -p postretro-engine --bin postretro-engine seam_pair_party -- --ignored
//! ```
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use postretro_entities::{
    ComponentKind, ComponentValue, KinematicMoverComponent, MoverCommand, Transform,
};
use postretro_level_loader::LevelWorld;
use winit::keyboard::KeyCode;

use super::lifecycle_test_fixtures::{script_ctx, test_app};
use super::seam_doorway_test_fixtures::tell_door;
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::trigger_system::TriggerSystem;

const GUEST: u64 = 7;
const LATE: u64 = 8;
/// The airlock's cover plate: map A's third mover.
const COVER: u32 = 2;
/// One map unit, in metres.
const UNIT: f32 = 0.0254;

/// `id`'s side of `pair`, or nothing if it is not baked.
fn side(pair: &str, id: &str) -> Option<LevelWorld> {
    let content = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/dev/maps");
    let (side, target) = match id {
        SOURCE => ("a", DESTINATION),
        _ => ("b", SOURCE),
    };
    let path = format!("{content}/{pair}-seam-{side}.prl");
    if !std::path::Path::new(&path).exists() {
        eprintln!("skipped: {path} is not baked");
        return None;
    }
    let mut world = postretro_level_loader::load_prl(&path).expect("it loads");
    for seam in &mut world.seams.seams {
        seam.target = target.to_owned();
    }
    Some(world)
}

fn airlock(id: &str) -> LevelWorld {
    side("airlock", id).unwrap()
}

fn puzzle(id: &str) -> LevelWorld {
    side("puzzle", id).unwrap()
}

fn dock(id: &str) -> LevelWorld {
    side("dock", id).unwrap()
}

/// A place in a map, in its units.
fn at(x: f32, y: f32, z: f32) -> Vec3 {
    // A body's middle stands about this far above the floor.
    Vec3::new(-y, z + 40.5, -x) * UNIT
}

/// The host and one guest in map A of `levels`, with the dev mod.
fn together(pair: &str, levels: Levels) -> Option<Party> {
    let [Some(_), Some(_)] = [SOURCE, DESTINATION].map(|id| side(pair, id)) else {
        return None;
    };
    let mut app = test_app();
    let ctx = script_ctx(&app);
    let mut primitives = postretro_scripting_core::primitives_registry::PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx);
    app.session.as_mut().unwrap().classname_dispatch =
        crate::scripting::builtins::ClassnameDispatch::new();
    crate::coop_fixture_tests::initialize_dev_mod(&mut app, &primitives);
    list_seam_levels(&app);
    app.boot_state = BootState::Frontend;
    // Doors shut themselves, as in a session a player starts.
    let session = app.session.as_mut().unwrap();
    let timers = session.scripting.auto_close_timers.clone();
    timers.set_enabled(true);
    session.trigger_system = TriggerSystem::with_mover_auto_close_timers(timers);
    let mut party = Party::hosted_by(app, levels);
    party.gather(&[GUEST]);
    Some(party)
}

/// `app`'s mover tagged `tag`, and how far it is from each end of its path.
pub(super) fn mover(app: &App, tag: &str) -> (KinematicMoverComponent, [f32; 2]) {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let mut movers = registry.iter_with_kind(ComponentKind::KinematicMover);
    let found = movers.find_map(|(id, value)| match value {
        ComponentValue::KinematicMover(mover)
            if registry.get_tags(id).unwrap().iter().any(|own| own == tag) =>
        {
            let at = registry.get_component::<Transform>(id).unwrap().position;
            let ends = [mover.waypoints[0], *mover.waypoints.last().unwrap()];
            Some((mover.clone(), ends.map(|end| end.distance(at))))
        }
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no mover `{tag}` in {}", app.running_level_identity()))
}

impl Party {
    /// The host stands at `host` and the guest at `guest`.
    fn stand_both(&mut self, host: Vec3, guest: Vec3) {
        self.stand_host(host);
        self.stand(GUEST, guest);
    }

    /// The level's mover tagged `tag` rests where its path begins.
    fn shut(&self, tag: &str) -> bool {
        let (mover, [from_start, _]) = mover(&self.relay.app, tag);
        !mover.started && from_start < 0.01
    }

    /// It rests where its path ends.
    fn open(&self, tag: &str) -> bool {
        mover(&self.relay.app, tag).1[1] < 0.01
    }

    /// The host looks along `yaw` and presses use.
    fn press_use(&mut self, yaw: f32) {
        self.app().camera.yaw = yaw;
        self.frames(2);
        for down in [true, false] {
            let input = &mut self.app().session.as_mut().unwrap().input_system;
            input.handle_keyboard_event(KeyCode::KeyE, down);
            self.frames(3);
        }
    }

    fn places(&self) -> [Vec3; 2] {
        let guest = self.relay.pawn(GUEST).expect("the guest plays");
        [local_pawn(&self.relay.app), guest].map(|pawn| {
            let ctx = script_ctx(&self.relay.app);
            let registry = ctx.registry.borrow();
            registry.get_component::<Transform>(pawn).unwrap().position
        })
    }

    /// Both cross to `id`, and play on where they stood.
    #[track_caller]
    fn both_cross_to(&mut self, id: &str) {
        let before = self.places();
        self.until_all_play_at(id);
        let after = self.places();
        println!("{id}: {before:?} to {after:?}");
        for (before, after) in before.into_iter().zip(after) {
            let moved = (after - before).with_y(0.0).length();
            assert!(moved < 0.3, "{before} to {after}");
        }
    }
}

#[test]
#[ignore = "the airlock pair baked"]
fn a_seam_pair_party_goes_through_the_airlock_and_back() {
    let Some(mut party) = together("airlock", airlock) else {
        return;
    };
    let chamber = [at(-32.0, 40.0, 0.0), at(32.0, -40.0, 0.0)];
    // As the last guard's death does.
    tell_door(&party.relay.app, COVER, MoverCommand::Start);
    party.until("the plate is up", |party| party.open("airlock_cover"));
    party.stand_both(at(-298.0, 176.0, 0.0), at(-440.0, -100.0, 0.0));
    // East is -z: no yaw.
    party.press_use(0.0);
    assert!(!party.shut("airlock_door_west"), "the button opens it");
    party.stand_both(chamber[0], chamber[1]);
    party.both_cross_to(DESTINATION);
    party.until("the way ahead", |party| !party.shut("airlock_door_east"));

    // One joins late, in B. Home: the guest walks in first, and the door they came
    // by opens for all three.
    party.gather(&[LATE]);
    party.stand_both(at(500.0, 0.0, 0.0), at(500.0, 60.0, 0.0));
    party.until("it shuts", |party| party.shut("airlock_door_east"));
    party.stand(GUEST, at(300.0, 0.0, 0.0));
    party.until("the guest opens it", |party| {
        !party.shut("airlock_door_east")
    });
    party.stand_both(chamber[0], chamber[1]);
    party.stand(LATE, at(96.0, 0.0, 0.0));
    party.both_cross_to(SOURCE);
    party.until("the way home", |party| !party.shut("airlock_door_west"));
}

#[test]
#[ignore = "the puzzle pair baked"]
fn a_seam_pair_party_goes_over_the_ledges_and_back() {
    let Some(mut party) = together("puzzle", puzzle) else {
        return;
    };
    // One who waits in the hallway holds the rest.
    party.stand_both(at(0.0, 0.0, 32.0), at(-500.0, 256.0, 0.0));
    party.frames(200);
    assert_eq!(party.relay.app.running_level_identity(), identity(SOURCE));
    party.stand_both(at(0.0, 0.0, 32.0), at(-40.0, -256.0, 16.0));
    party.both_cross_to(DESTINATION);

    party.stand_both(at(900.0, -256.0, 72.0), at(860.0, -100.0, 72.0));
    party.frames(60);
    party.stand_both(at(0.0, 0.0, 32.0), at(40.0, 256.0, 16.0));
    party.both_cross_to(SOURCE);
}

#[test]
#[ignore = "the dock pair baked"]
fn a_seam_pair_party_rides_into_the_dock_and_back() {
    let Some(mut party) = together("dock", dock) else {
        return;
    };
    let landing = |x: f32, y: f32| at(-816.0 + x, y, -400.0);
    party.stand_both(at(-930.0, 0.0, -416.0), at(-930.0, 60.0, -416.0));
    party.until("the platform is called", |party| !party.shut("dock_ride"));
    party.frames(300);
    party.until("it is down", |party| party.open("dock_ride"));
    party.stand_both(landing(30.0, 0.0), landing(-10.0, 0.0));
    party.frames(10);
    // North is -x: a quarter turn left.
    party.press_use(std::f32::consts::FRAC_PI_2);
    party.until_docked();
    party.both_cross_to(DESTINATION);
    party.until("the way ahead", |party| !party.shut("dock_door_east"));

    party.stand_both(at(400.0, -100.0, 0.0), at(400.0, 0.0, 0.0));
    party.until("it shuts", |party| party.shut("dock_door_east"));
    party.stand(GUEST, at(200.0, 0.0, 0.0));
    party.until("the guest opens it", |party| !party.shut("dock_door_east"));
    party.stand_both(at(30.0, 0.0, 16.0), at(-30.0, 0.0, 16.0));
    party.both_cross_to(SOURCE);
    party.until("the ride down", |party| !party.shut("dock_ride"));
    party.ride_until("it carried them down", |party| party.open("dock_ride"));
    assert!(party.places()[0].y < -9.0);
}

impl Party {
    /// The host rides, the guest beside them, until `done`. This rig ticks no
    /// guest's pawn, so the platform cannot carry one.
    #[track_caller]
    fn ride_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..900 {
            if done(self) {
                return;
            }
            let [host, _] = self.places();
            self.stand(GUEST, host + Vec3::Z * 40.0 * UNIT);
            self.frame();
        }
        panic!("it never came to this: {what}; {:?}", self.places());
    }

    fn until_docked(&mut self) {
        self.ride_until("it comes up", |party| party.places()[0].y > -2.0);
        self.ride_until("it docks, and the door shuts behind it", |party| {
            party.shut("dock_ride") && party.shut("dock_door_west")
        });
    }
}
