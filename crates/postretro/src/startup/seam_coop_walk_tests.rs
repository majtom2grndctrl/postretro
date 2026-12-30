//! A guest's whole engine, joined to the host over a real loopback socket, walks
//! through a seamless seam by its own keys: what it sends moves its pawn, and
//! where that pawn's eye goes loads the next level on the host.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use postretro_entities::MoverCommand;
use postretro_entities::{EntityId, Transform};
use winit::keyboard::KeyCode;

use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_doorway_test_fixtures::{INSIDE, WEST_DOOR, arrives_from, tell_door};
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::session_entry_tests::single_player_at_menu;
use super::spawn_pose_stand_in_fixtures::ClientView;
use super::*;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::netcode::NetEndpoint;

/// The host, and the guest whose keys the test holds.
pub(super) struct Walk {
    pub(super) party: Party,
    pub(super) walker: Guest,
}

impl Walk {
    /// Both in [`SOURCE`], the guest's pawn moved by its own engine.
    fn joined() -> Self {
        let view = single_player_at_menu(Vec::new());
        list_seam_levels(&view.app);
        give_health(&view.app);
        Self::between(Party::of(&[]), view)
    }

    /// The engine at its menu in `view` joins `party`'s host, and plays.
    pub(super) fn between(party: Party, view: ClientView) -> Self {
        let mut walk = Self {
            walker: Guest::running(0, view),
            party,
        };
        let address = walk.party.relay.address();
        assert!(walk.walker.view.app.join_from_frontend(address));
        walk.until("the guest plays", |walk| walk.own_pawn().is_some());
        walk
    }

    pub(super) fn frame(&mut self) {
        self.party.frame();
        let app = &mut self.walker.view.app;
        if app.level_is_installed_state() {
            let exit = TestExit::default();
            OffscreenFrame::owing(app, 1).play(app, &exit);
        } else {
            let _ = app.poll_world_less_transport(0.025);
        }
        self.walker.load_what_it_was_told(self.party.levels);
        // The sockets and what delays them run on threads of their own.
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    #[track_caller]
    pub(super) fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..2000 {
            if done(self) {
                return;
            }
            self.frame();
        }
        panic!(
            "it never came to this: {what}; the guest loaded {:?} and stands at {:?}, on the host at {:?}; {:?}",
            self.walker.loads,
            self.own_pawn()
                .map(|pawn| self.stands(&self.walker.view.app, pawn)),
            self.hosts_pawn()
                .map(|pawn| self.stands(&self.party.relay.app, pawn)),
            self.party.relay.app.seam_transition,
        );
    }

    /// The pawn the guest's own engine moves.
    pub(super) fn own_pawn(&self) -> Option<EntityId> {
        let ctx = script_ctx(&self.walker.view.app);
        let registry = ctx.registry.borrow();
        registry.local_player_movement_pawn()
    }

    /// The same player's pawn on the host.
    fn hosts_pawn(&self) -> Option<EntityId> {
        let seats = self.party.relay.seats();
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let mut pawns = seats
            .seats()
            .into_iter()
            .filter_map(|seat| registry.pawn_for_seat(seat));
        pawns.find(|&pawn| Some(pawn) != registry.local_player_pawn())
    }

    fn stands(&self, app: &App, pawn: EntityId) -> Vec3 {
        let ctx = script_ctx(app);
        let registry = ctx.registry.borrow();
        registry.get_component::<Transform>(pawn).unwrap().position
    }

    fn own_position(&self) -> Vec3 {
        self.stands(&self.walker.view.app, self.own_pawn().expect("it plays"))
    }

    /// The guest turns to `target` and holds, or lets go of, the forward key.
    fn walk_to(&mut self, target: Vec3, held: bool) {
        let to = target - self.own_position();
        let app = &mut self.walker.view.app;
        (app.camera.yaw, app.camera.pitch) = (f32::atan2(-to.x, -to.z), 0.0);
        let input = &mut app.session.as_mut().unwrap().input_system;
        input.handle_keyboard_event(KeyCode::KeyW, held);
    }

    /// The level clock the guest reads the host's by, and the host's.
    fn clocks(&self) -> (Option<f64>, u64) {
        let guest = self.walker.view.app.session.as_ref().unwrap();
        let Some(NetEndpoint::Client {
            replication,
            time_sync,
            ..
        }) = guest.net_endpoint.as_ref()
        else {
            panic!("a guest");
        };
        let now = guest.scripting.script_ctx.presentation_script_time.get();
        let host = self.party.relay.app.session.as_ref().unwrap();
        (
            replication.host_level_tick(now, time_sync.rtt_micros()),
            host.scripting.scheduler.level_tick(),
        )
    }

    /// Through the door, from start to finish.
    fn cross(&mut self) {
        let host = |walk: &Self| walk.party.relay.app.running_level_identity();
        tell_door(&self.party.relay.app, WEST_DOOR, MoverCommand::Start);
        self.frame();
        self.walk_to(INSIDE, true);
        while self.party.relay.app.seam_transition.prefetch().is_none() {
            let x = self
                .stands(&self.party.relay.app, self.hosts_pawn().unwrap())
                .x;
            assert!(x < 16.0, "their eye is in the door's room at {x}");
            self.frame();
        }
        let x = self
            .stands(&self.party.relay.app, self.hosts_pawn().unwrap())
            .x;
        assert!(x > 14.0, "nobody's was yet at {x}");
        self.until("they are through the first door", |walk| {
            walk.own_position().x > 16.5
        });
        tell_door(&self.party.relay.app, WEST_DOOR, MoverCommand::Reverse);
        self.until("the host swapped", |walk| {
            host(walk) == identity(DESTINATION)
        });
        self.walker
            .view
            .app
            .session
            .as_mut()
            .unwrap()
            .input_system
            .handle_keyboard_event(KeyCode::KeyW, false);
        self.until("the guest plays on", |walk| {
            walk.walker.runs() == Some(identity(DESTINATION)) && walk.own_pawn().is_some()
        });
        for _ in 0..200 {
            self.frame();
        }
        assert_eq!(self.walker.loads, [SOURCE, DESTINATION]);
        let (own, hosts) = (self.own_position(), self.hosts_pawn().unwrap());
        let hosts = self.stands(&self.party.relay.app, hosts);
        assert!(own.distance(hosts) < 0.2, "{own:?} is {hosts:?}");
        // They came in at the seam's near edge.
        let door = arrives_from(INSIDE);
        assert!(own.distance(door) < 6.0, "{own:?} by {door:?}");
        let (reads, runs) = self.clocks();
        let reads = reads.expect("a reading");
        assert!((reads - runs as f64).abs() < 12.0, "{reads} for {runs}");
    }
}

#[test]
fn a_guest_walks_the_party_through_the_door_by_their_own_keys() {
    Walk::joined().cross();
}

#[cfg(feature = "dev-tools")]
#[test]
fn a_guest_walks_through_over_a_link_that_delays_and_loses() {
    let mut walk = Walk::joined();
    let guest = walk.walker.view.app.session.as_mut().unwrap();
    let endpoint = guest.net_endpoint.as_mut().unwrap();
    endpoint.set_lag_profile(postretro_net::lag_proxy::LagProfile {
        delay_ms: 15,
        jitter_ms: 20,
        loss_probability: 0.05,
    });
    walk.cross();
}
