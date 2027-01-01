//! The dev seam pairs walked as a player walks them, there and back: real maps,
//! doors, buttons, platforms, scripts, sight and streaming; a frame for every
//! tick, drawn offscreen. Places are in map units, as each pair's generator and
//! README give them.
//!
//! On demand, with the pairs baked beside their maps
//! (`content/dev/maps/airlock-seam.README.md` and its like):
//!
//! ```text
//! POSTRETRO_REQUIRE_GPU=1 cargo test -p postretro-engine --bin postretro-engine \
//!   seam_pair_walk -- --ignored --nocapture --test-threads=1
//! ```
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use glam::Vec2;
use postretro_entities::{EntityId, KinematicMoverComponent};
use postretro_test_log_capture::LogCapture;
use winit::keyboard::KeyCode;

use super::*;
use crate::session::role_state::{RoleBoundState, SessionRole, apply_role};
use crate::startup::lifecycle::seam_pair_party_tests::mover;
use crate::trigger_system::TriggerSystem;

#[path = "lifecycle_airlock_walk_tests.rs"]
mod airlock;
#[path = "lifecycle_dock_walk_tests.rs"]
mod dock;
#[path = "lifecycle_puzzle_walk_tests.rs"]
mod puzzle;

/// One map unit, in metres.
const UNIT: f32 = 0.0254;
/// Half a minute of ticks: no one leg of a walk takes as long.
const MOST_FRAMES: usize = 1800;
/// How near a place counts as there, in map units.
const THERE: f32 = 8.0;
/// More than a player moves in a tick, in metres.
const ONE_STEP: f32 = 0.35;
/// How far a player runs up to a jump, in map units.
const RUN_UP: f32 = 40.0;

/// A player alone in one of a pair's maps, who heals between frames.
struct Walk {
    rig: Rig,
    pair: &'static str,
    log: LogCapture,
    printed: usize,
    /// Whether the next map's load moves on.
    loads: bool,
    /// Whether the player heals.
    heals: bool,
    /// The player's place at each swap, and whether they stood on something.
    crossings: Vec<(Vec3, bool)>,
}

impl Walk {
    /// At the start of `pair`'s map A; `None` with no bake or no adapter.
    fn into(pair: &'static str, test: &str) -> Option<Self> {
        let maps = ["a", "b"].map(|side| format!("{pair}-{side}"));
        if !maps.iter().all(|map| dev_map(map).is_some()) {
            return None;
        }
        let mut rig = Rig::new(test)?;
        let listed = maps
            .each_ref()
            .map(|map| catalog_map(map, &format!("maps/{map}.prl"), map, &[]));
        let ctx = script_ctx(&rig.app);
        ctx.data_registry.borrow_mut().replace_maps(listed.into());
        play_alone(&mut rig.app);
        let log = LogCapture::start();
        let first = LevelSource::Catalog(maps[0].clone());
        rig.app.enqueue_level_request(LevelRequest::Load(first));
        run_to_commit(&mut rig.app, &rig.exit, &maps[0]);
        let mut walk = Self {
            rig,
            pair,
            log,
            printed: 0,
            loads: true,
            heals: true,
            crossings: Vec::new(),
        };
        walk.play_frame(true);
        walk.frames(60);
        assert!(walk.grounded(), "the start has a floor");
        Some(walk)
    }

    /// One frame as play runs it, but for its window.
    fn play_frame(&mut self, first: bool) {
        let from = (self.map(), self.body());
        if self.heals {
            heal_player(&mut self.rig.app);
        }
        let (app, exit) = (&mut self.rig.app, &self.rig.exit);
        let mut frame = OffscreenFrame::next_tick(app);
        assert_eq!(app.boot_state, BootState::Running, "no loading screen");
        app.dispatch_prefetch_target();
        if self.loads {
            app.poll_beside_level_load(exit);
        }
        if first {
            frame.follow_commit(app);
        }
        frame.play(app, exit);
        let _ = frame.size_pools(app);
        app.settle_held_prefetch();
        frame.prepare(app);
        frame.draw(app, DrawInstead::default());
        let renderer = app.renderer.as_mut().unwrap();
        renderer.take_timed_frame_passes().expect("pass times");
        let _ = frame.close(app);
        assert!(app.level_requests.is_empty(), "no loading screen asked for");
        if self.map() != from.0 {
            // Both maps measure from the origin, so the player stays put.
            let at = self.body();
            assert!(at.distance(from.1) < ONE_STEP, "from {} to {at}", from.1);
            self.crossings.push((self.place(), self.grounded()));
            println!(
                "in {} at {}, {}",
                self.map(),
                self.place(),
                if self.grounded() {
                    "standing"
                } else {
                    "in the air"
                }
            );
        }
    }

    /// Print what the log told of the seam since the last time.
    fn tell(&mut self) {
        for line in told(&self.log).split_off(self.printed) {
            println!("  {line}");
            self.printed += 1;
        }
    }

    fn frame(&mut self) {
        self.play_frame(false);
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    /// Frames until `done`, and how many.
    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> usize {
        for count in 0..MOST_FRAMES {
            if done(self) {
                println!("{what}, after {count} frames, at {}", self.place());
                self.tell();
                return count;
            }
            self.frame();
        }
        self.tell();
        panic!("{what}: never; at {} in {}", self.place(), self.map());
    }

    /// The running map's side of the pair: `a` or `b`.
    fn map(&self) -> String {
        let map = self.rig.app.running_level_identity();
        map.trim_start_matches(self.pair)
            .trim_start_matches('-')
            .to_owned()
    }

    fn pawn(&self) -> EntityId {
        let ctx = script_ctx(&self.rig.app);
        let registry = ctx.registry.borrow();
        registry.local_player_movement_pawn().expect("a player")
    }

    fn body(&self) -> Vec3 {
        let pawn = self.pawn();
        let ctx = script_ctx(&self.rig.app);
        let registry = ctx.registry.borrow();
        registry.get_component::<Transform>(pawn).unwrap().position
    }

    /// Where the player is, in map units: their middle.
    fn place(&self) -> Vec3 {
        let body = self.body();
        Vec3::new(-body.z, -body.x, body.y) / UNIT
    }

    fn grounded(&self) -> bool {
        let pawn = self.pawn();
        let ctx = script_ctx(&self.rig.app);
        let registry = ctx.registry.borrow();
        let movement = registry.get_component::<PlayerMovementComponent>(pawn);
        movement.unwrap().is_grounded()
    }

    fn hold(&mut self, key: KeyCode, down: bool) {
        let input = &mut self.rig.app.session.as_mut().unwrap().input_system;
        input.handle_keyboard_event(key, down);
    }

    fn tap(&mut self, key: KeyCode) {
        self.hold(key, true);
        self.frames(3);
        self.hold(key, false);
        self.frames(3);
    }

    fn face(&mut self, (x, y): (f32, f32)) -> f32 {
        let to = Vec3::new(x, y, 0.0) - self.place().with_z(0.0);
        // North on a map is -x in the engine, east is -z.
        self.rig.app.camera.yaw = f32::atan2(to.y, to.x);
        self.rig.app.camera.pitch = 0.0;
        to.length()
    }

    /// Walk straight to each of `places` in turn.
    #[track_caller]
    fn walk(&mut self, places: &[(f32, f32)]) {
        for &place in places {
            self.hold(KeyCode::KeyW, true);
            let mut frames = 0;
            while self.face(place) > THERE {
                self.frame();
                frames += 1;
                let (at, map) = (self.place(), self.map());
                assert!(
                    frames < MOST_FRAMES / 3,
                    "no way to {place:?}: at {at} in {map}"
                );
            }
        }
        self.hold(KeyCode::KeyW, false);
    }

    /// Run off `edge` towards `landing`, jump there, and let go over it.
    #[track_caller]
    fn jump(&mut self, edge: (f32, f32), landing: (f32, f32)) {
        let along = Vec2::from(landing) - Vec2::from(edge);
        let (length, along) = (along.length(), along.normalize());
        let past = |walk: &Self| (walk.place().truncate() - Vec2::from(edge)).dot(along);
        self.walk(&[(Vec2::from(edge) - along * RUN_UP).into()]);
        self.frames(20);
        self.hold(KeyCode::KeyW, true);
        while past(self) < 0.0 {
            self.face(landing);
            self.frame();
        }
        self.tap(KeyCode::Space);
        let mut frames = 0;
        while !self.grounded() {
            if past(self) < length {
                self.face(landing);
            } else {
                self.hold(KeyCode::KeyW, false);
            }
            self.frame();
            frames += 1;
            assert!(frames < MOST_FRAMES, "in the air at {}", self.place());
        }
        self.hold(KeyCode::KeyW, false);
        self.frames(10);
        println!("jumped {edge:?} to {}", self.place());
    }

    /// The level's mover tagged `tag`, and how far it is from each end of its path.
    fn mover(&self, tag: &str) -> (KinematicMoverComponent, [f32; 2]) {
        mover(&self.rig.app, tag)
    }

    /// The mover rests where its path begins.
    fn shut(&self, tag: &str) -> bool {
        let (mover, [from_start, _]) = self.mover(tag);
        !mover.started && from_start < 0.01
    }

    /// The mover rests where its path ends.
    fn open(&self, tag: &str) -> bool {
        let (_, [_, from_end]) = self.mover(tag);
        from_end < 0.01
    }

    /// Hold the next map's load where it is until told to go on.
    fn hold_the_load(&mut self, held: bool) {
        self.loads = !held;
    }

    fn waits(&self) -> bool {
        self.rig.app.seam_transition.wait_open()
    }

    /// Nothing ended in, or came near, a loading screen.
    fn assert_no_fallback(&self) {
        let warned: Vec<_> = told(&self.log)
            .into_iter()
            .filter(|line| line.contains("loading screen") || line.contains("refused"))
            .collect();
        assert_eq!(warned, [""; 0]);
    }
}

/// The session plays alone, as a real one does: its player has a seat, and doors
/// shut behind them.
fn play_alone(app: &mut App) {
    let ctx = script_ctx(app);
    let session = app.session.as_mut().unwrap();
    let alone = RoleBoundState::derive(SessionRole::SinglePlayer, None);
    let mut registry = ctx.registry.borrow_mut();
    apply_role(
        &mut session.scripting,
        &mut session.seat_table,
        &mut registry,
        &alone,
    );
    let timers = session.scripting.auto_close_timers.clone();
    session.trigger_system = TriggerSystem::with_mover_auto_close_timers(timers);
}

/// Every line a crossing told, as they came.
fn told(log: &LogCapture) -> Vec<String> {
    let lines = log.records().into_iter().map(|record| record.message);
    lines
        .filter(|line| line.contains("seam") || line.contains("[Swap]"))
        .collect()
}
