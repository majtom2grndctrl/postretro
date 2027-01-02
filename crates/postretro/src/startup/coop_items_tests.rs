//! A host and the friends who joined it, each a whole engine in the same mod,
//! over real loopback sockets: what each sees of the world's items, what their
//! own keys take, and what their own screen then says.
//! See: context/lib/testing_guide.md §4 · context/lib/items.md §3, §5

#[path = "coop_items_tests/content_fixture_tests.rs"]
mod content_fixture_tests;
#[path = "coop_items_tests/coop_action_key_tests.rs"]
mod coop_action_key_tests;
#[path = "coop_items_tests/coop_action_prompt_tests.rs"]
mod coop_action_prompt_tests;
#[path = "coop_items_tests/coop_continue_tests.rs"]
mod coop_continue_tests;
#[path = "coop_items_tests/coop_dropped_weapon_tests.rs"]
mod coop_dropped_weapon_tests;
#[path = "coop_items_tests/coop_hud_slots_tests.rs"]
mod coop_hud_slots_tests;
#[path = "coop_items_tests/coop_item_contention_tests.rs"]
mod coop_item_contention_tests;
#[path = "coop_items_tests/coop_per_player_point_tests.rs"]
mod coop_per_player_point_tests;
#[path = "coop_items_tests/coop_point_rules_tests.rs"]
mod coop_point_rules_tests;
#[path = "coop_items_tests/coop_resource_prediction_tests.rs"]
mod coop_resource_prediction_tests;
#[path = "coop_items_tests/coop_sales_tests.rs"]
mod coop_sales_tests;
#[path = "coop_items_tests/guest_screen_tests.rs"]
mod guest_screen_tests;
#[cfg(feature = "dev-tools")]
#[path = "coop_items_tests/returned_item_over_loss_tests.rs"]
mod returned_item_over_loss_tests;
#[path = "coop_items_tests/save_run_verb_tests.rs"]
mod save_run_verb_tests;
#[path = "coop_items_tests/world_fixture_tests.rs"]
mod world_fixture_tests;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::f32::consts::FRAC_PI_2;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use glam::Vec3;
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::health::{HealthComponent, set_health_absolute};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::slot_table::SlotValue;
use postretro_entities::{ComponentKind, EntityId, Transform};
use postretro_foundation::Seat;
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::store_identity::StoreIdentityLedger;
use postretro_scripting_core::ui::expressions::retain_trees_with_bound_expressions;
use postretro_sim::life_state_commands::set_life_state;
use postretro_ui::modal_stack::ScopeTier;
use winit::event::{MouseButton, MouseScrollDelta};
use winit::keyboard::KeyCode;

use self::content_fixture_tests::*;
use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_party_test_fixtures::{Guest, Party};
use super::seam_test_fixtures::{
    DESTINATION, SOURCE, list_seam_levels, local_pawn, place, place_client, seam_app,
};
use super::session_entry_tests::single_player_at_menu;
use super::session_membership::LeaveCause;
use super::spawn_pose_handoff_fixtures::MOD_ID;
use crate::App;
use crate::coop_fixture_tests::initialize_mod;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::input::{
    Activator, ActivatorKind, AuthorBinding, AuthorLayer, Command, DeviceClass, PhysicalInput,
};
use crate::netcode::{ClientTimeSync, HOLD_WINDOW, NetEndpoint};
use crate::startup::map_groups_test_map::{METRES_PER_MAP_UNIT, RoomMap, load};
use crate::startup::teleporters_surface_tests::register_teleporter_and_trigger_primitives;
use crate::startup::{LevelRequest, LevelSource};
use crate::trigger_system::TriggerSystem;

thread_local! {
    /// The compiled level everyone in this thread's test plays.
    static LEVEL: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn the_level(_: &str) -> LevelWorld {
    LEVEL.with_borrow(|bytes| load(bytes))
}

/// How tall a player's eye stands over the middle of their body.
const EYE: f32 = 0.5;
/// What one frame is to the input layer's clock.
const FRAME_S: f64 = 1.0 / 60.0;
/// Frames for a press to reach the host and its answer to come back.
const ROUND_TRIP: usize = 40;
const PATIENCE: usize = 1500;

/// The host's own number among the players; friends count up from one.
const HOST: usize = 0;
/// Who the host plays, and no friend does.
const HOST_CHARACTER: [u8; 16] = [0xee; 16];

/// A friend's engine, and who they are to the host.
struct Friend {
    guest: Guest,
    /// The character they join as; none joins without one.
    character: Option<u8>,
    /// Where their own machine saves, if it does.
    saves: Option<PathBuf>,
}

impl Friend {
    /// One frame of their own engine's.
    fn frame(&mut self) {
        let app = &mut self.guest.view.app;
        if app.level_is_installed_state() {
            let mut frame = OffscreenFrame::owing(app, 1);
            // It may open by leaving its level for the one the host is going to.
            if app.level_is_installed_state() {
                frame.play(app, &TestExit::default());
            }
        } else {
            let _ = app.poll_world_less_transport(FRAME_S as f32);
        }
        self.guest.load_what_it_was_told(the_level);
    }
}

struct Coop {
    party: Party,
    friends: Vec<Friend>,
    source: String,
    /// The height a standing player's body has over the floor.
    floor: f32,
    now: f64,
    /// `now` in microseconds, which each friend's engine measures the host by.
    clock: Arc<AtomicU64>,
}

/// `app` runs the mod `source` is.
fn run_mod(app: &mut App, source: &str) {
    let ctx = script_ctx(app);
    let mut primitives = PrimitiveRegistry::new();
    crate::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let manifest = initialize_mod(app, &primitives, "start-script.js", source);
    let trees = retain_trees_with_bound_expressions(manifest.ui_trees, &ctx);
    register_teleporter_and_trigger_primitives(app, &ctx);
    let session = app.session.as_mut().unwrap();
    session
        .modal_stack
        .register_script_trees(trees, ScopeTier::Mod);
    let scripting = &mut session.scripting;
    postretro_sim::item_spawner::register_sequenced_item_spawn_primitives(
        &mut scripting.sequence_registry,
        ctx.clone(),
        scripting.spawn_context.clone(),
    );
    postretro_sim::transactions::register_transaction_reaction_primitives(
        &mut scripting.reaction_registry,
        ctx.clone(),
    );
    postretro_sim::transactions::register_sequenced_transaction_primitives(
        &mut scripting.sequence_registry,
        ctx,
    );
    session.trigger_system =
        TriggerSystem::with_mover_auto_close_timers(scripting.auto_close_timers.clone())
            .with_spawn_context(scripting.spawn_context.clone());
    // The id every relay host in these tests answers for.
    let runtime = &mut scripting.script_runtime;
    runtime.commit_mod_identity_for_test(MOD_ID, "1");
    let slots = runtime.committed_store_slots().clone();
    runtime.commit_store_identity_for_test(slot_ledger(&slots), slots);
    list_seam_levels(app);
    bind_trade(app, ActivatorKind::Press, KeyCode::KeyT);
}

/// The durable keys of `slots`, without which none reaches a guest.
fn slot_ledger(slots: &BTreeSet<String>) -> StoreIdentityLedger {
    let keyed: Vec<String> = slots
        .iter()
        .enumerate()
        .map(|(index, slot)| format!(r#""{slot}": "k{index:016x}""#))
        .collect();
    let json = format!(r#"{{ "version": 1, "slots": {{ {} }} }}"#, keyed.join(", "));
    StoreIdentityLedger::parse(&json).unwrap()
}

/// `trade_wieldable` on `key`; the engine binds it to nothing.
fn bind_trade(app: &mut App, kind: ActivatorKind, key: KeyCode) {
    let input = PhysicalInput::Key(key);
    let binding = AuthorBinding {
        input,
        activator: Activator {
            kind,
            threshold: 1.0,
        },
    };
    let mut author = AuthorLayer::default();
    author.manifest_order.push(Command::TradeWieldable);
    author.defaults.insert(
        (Command::TradeWieldable, DeviceClass::of(input)),
        vec![binding],
    );
    let session = app.session.as_mut().unwrap();
    session.bindings.set_author_layer(author);
}

impl Coop {
    /// A host alone in `map`, playing the mod `source` is.
    fn hosting(source: String, map: RoomMap) -> Self {
        LEVEL.set(map.compile_bytes());
        let mut app = seam_app();
        run_mod(&mut app, &source);
        let session = app.session.as_mut().unwrap();
        session.player_options.player_id = Some(HOST_CHARACTER);
        let party = Party::hosted_by(app, the_level);
        let mut coop = Self {
            party,
            friends: Vec::new(),
            source,
            floor: 0.0,
            now: 0.0,
            clock: Arc::default(),
        };
        coop.frames(30);
        coop.floor = coop.position(HOST).y;
        coop
    }

    /// [`Self::hosting`], joined by a friend for each of `characters`.
    fn with(source: String, map: RoomMap, characters: &[Option<u8>]) -> Self {
        let mut coop = Self::hosting(source, map);
        for &character in characters {
            coop.join(character);
        }
        coop.stand_aside();
        coop
    }

    /// Everybody steps out of everybody's way.
    fn stand_aside(&mut self) {
        for (who, &aside) in ASIDE[..=self.friends.len()].iter().enumerate() {
            self.stand(who, aside);
        }
        self.frames(ROUND_TRIP);
    }

    /// A friend joins as `character`, and plays. Their number.
    #[track_caller]
    fn join(&mut self, character: Option<u8>) -> usize {
        self.join_saving(character, None)
    }

    /// [`Self::join`], from a machine that saves to `saves`.
    #[track_caller]
    fn join_saving(&mut self, character: Option<u8>, saves: Option<PathBuf>) -> usize {
        let friend = self.friend_joining(character, saves);
        self.friends.push(friend);
        let who = self.friends.len();
        self.until("the friend plays", |coop| coop.plays(who));
        who
    }

    fn friend_joining(&self, character: Option<u8>, saves: Option<PathBuf>) -> Friend {
        let mut view = single_player_at_menu(Vec::new());
        run_mod(&mut view.app, &self.source);
        let session = view.app.session.as_mut().unwrap();
        session.player_options.player_id = character.map(|id| [id; 16]);
        if saves.is_some() {
            session.data_dir.clone_from(&saves);
            crate::session::saves::boot_restore(session);
            session.state_store_lifecycle.mark_restore_completed();
            let saves = &session.saves;
            if saves.declares_slots() && saves.selected_character().is_none() {
                coop_continue_tests::make_a_character(&mut view.app);
            }
        }
        let address = self.party.relay.address();
        assert!(view.app.join_from_frontend(address));
        // Frames here take no time at all, and a round trip is measured in it.
        let endpoint = view.app.session.as_mut().unwrap().net_endpoint.as_mut();
        let Some(NetEndpoint::Client { time_sync, .. }) = endpoint else {
            panic!("a friend's engine is a client's");
        };
        **time_sync = ClientTimeSync::with_virtual_clock(self.clock.clone());
        Friend {
            guest: Guest::running(0, view),
            character,
            saves,
        }
    }

    /// `who` leaves the session, and the host has noticed.
    #[track_caller]
    fn leave(&mut self, who: usize) {
        let seat = self.seat(who);
        assert!(self.app(who).leave_session(LeaveCause::Own));
        self.until("the host sees them go", |coop| {
            coop.party.relay.seats().client_for_seat(seat).is_none()
        });
    }

    /// [`Self::leave`], the host's word of what they hold heard first: a leave
    /// waits for it, and here the host has no thread of its own to answer on.
    #[track_caller]
    fn leave_with_their_character(&mut self, who: usize) {
        assert!(self.app(who).request_final_character_for_leave());
        self.until("the host says what they hold", |coop| {
            coop.app_ref(who).received_final_character.is_some()
        });
        self.leave(who);
    }

    /// `who`, who left, joins again with a fresh engine as who they were.
    #[track_caller]
    fn rejoin(&mut self, who: usize) {
        let Friend {
            character, saves, ..
        } = &self.friends[who - 1];
        self.friends[who - 1] = self.friend_joining(*character, saves.clone());
        self.until("the friend plays again", |coop| coop.plays(who));
    }

    /// `who`'s engine dies without a word, and they join again while the host
    /// still takes their old connection for live. Its client id.
    #[track_caller]
    fn crash_and_rejoin(&mut self, who: usize) -> u64 {
        let seat = self.seat(who);
        let old = self.party.relay.seats().client_for_seat(seat);
        self.rejoin(who);
        old.expect("the host has not missed them")
    }

    /// The host finds that the connection of `client` is dead, which takes it
    /// longer than a test may.
    fn find_dead(&mut self, client: u64) {
        let ctx = script_ctx(&self.party.relay.app);
        let seats = self.party.relay.seats_mut();
        let seat = seats.hold_disconnected_client(&mut ctx.registry.borrow_mut(), client);
        assert!(seat.is_some());
        self.frames(ROUND_TRIP);
    }

    /// The host takes everyone to another level: the same map again.
    #[track_caller]
    fn change_level(&mut self) {
        self.go_to(DESTINATION);
    }

    /// The host takes everyone to the level `id`.
    #[track_caller]
    fn go_to(&mut self, id: &str) {
        let next = LevelRequest::Load(LevelSource::Catalog(id.into()));
        self.app(HOST).enqueue_level_request(next);
        self.until("everyone plays the next level", |coop| {
            (0..=coop.friends.len()).all(|who| {
                let app = coop.app_ref(who);
                app.level_is_installed_state()
                    && app.running_level_identity() == id
                    && coop.plays(who)
            })
        });
        self.stand_aside();
    }

    /// Every seat kept for somebody who left is given up.
    fn outlast_the_holds(&mut self) {
        let over = HOLD_WINDOW + Duration::from_millis(1);
        self.party.relay.seats_mut().advance_hold_clock(over);
        self.frames(2);
    }

    /// Their own engine moves their pawn, which the host moves too.
    fn plays(&self, who: usize) -> bool {
        let own = script_ctx(self.app_ref(who))
            .registry
            .borrow()
            .local_player_movement_pawn();
        own.is_some()
            && self
                .seat_of(who)
                .is_some_and(|seat| self.pawn_of(seat).is_some())
    }

    fn app_ref(&self, who: usize) -> &App {
        match who {
            HOST => &self.party.relay.app,
            friend => &self.friends[friend - 1].guest.view.app,
        }
    }

    fn app(&mut self, who: usize) -> &mut App {
        match who {
            HOST => &mut self.party.relay.app,
            friend => &mut self.friends[friend - 1].guest.view.app,
        }
    }

    fn seat_of(&self, who: usize) -> Option<Seat> {
        if who == HOST {
            return Some(Seat(0));
        }
        match self.app_ref(who).session.as_ref()?.net_endpoint.as_ref()? {
            NetEndpoint::Client { session_status, .. } => session_status.local_seat(),
            NetEndpoint::Host { .. } => None,
        }
    }

    fn seat(&self, who: usize) -> Seat {
        self.seat_of(who).expect("a seat")
    }

    fn pawn_of(&self, seat: Seat) -> Option<EntityId> {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        registry.pawn_for_seat(seat)
    }

    /// `who`'s pawn in the host's world, which alone decides.
    fn pawn(&self, who: usize) -> EntityId {
        if who == HOST {
            return local_pawn(&self.party.relay.app);
        }
        self.pawn_of(self.seat(who)).expect("a pawn")
    }

    fn advance_clocks(&mut self) {
        self.now += FRAME_S;
        let micros = (self.now * 1e6) as u64;
        self.clock.store(micros, Ordering::Relaxed);
    }

    /// One frame of everybody's.
    fn frame(&mut self) {
        self.advance_clocks();
        for who in 0..=self.friends.len() {
            let now = self.now;
            let session = self.app(who).session.as_mut().unwrap();
            session.input_system.stop_clock_at(now);
        }
        self.party.frame();
        for friend in &mut self.friends {
            friend.frame();
        }
        // The sockets, and what delays them, run on threads of their own.
        std::thread::sleep(Duration::from_millis(2));
    }

    /// A frame of `who`'s alone. Nobody else's engine runs, the host's neither.
    fn frame_of(&mut self, who: usize) {
        self.advance_clocks();
        let now = self.now;
        let session = self.app(who).session.as_mut().unwrap();
        session.input_system.stop_clock_at(now);
        self.friends[who - 1].frame();
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..PATIENCE {
            if done(self) {
                return;
            }
            self.frame();
        }
        panic!("it never came to this: {what}");
    }

    /// Every friend's packets are delayed and some of them lost from now on.
    #[cfg(feature = "dev-tools")]
    fn worsen_the_links(&mut self) {
        for friend in &mut self.friends {
            let session = friend.guest.view.app.session.as_mut().unwrap();
            let endpoint = session.net_endpoint.as_mut().unwrap();
            endpoint.set_lag_profile(postretro_net::lag_proxy::LagProfile {
                delay_ms: 15,
                jitter_ms: 20,
                loss_probability: 0.1,
            });
        }
    }

    fn position(&self, who: usize) -> Vec3 {
        let ctx = script_ctx(&self.party.relay.app);
        let registry = ctx.registry.borrow();
        let pawn = self.pawn(who);
        registry.get_component::<Transform>(pawn).unwrap().position
    }

    /// Where a player who stands at `spot` has their body.
    fn on_floor(&self, [x, y]: Spot) -> Vec3 {
        let metres = METRES_PER_MAP_UNIT;
        Vec3::new(-y as f32 * metres, self.floor, -x as f32 * metres)
    }

    fn stand(&mut self, who: usize, spot: Spot) {
        let (pawn, at) = (self.pawn(who), self.on_floor(spot));
        if who == HOST {
            place(&self.party.relay.app, pawn, at, 0.0, Vec3::ZERO);
        } else {
            place_client(&mut self.party.relay.app, pawn, at);
        }
    }

    /// Stand `who` a step short of `spot`, looking at what lies there.
    fn face(&mut self, who: usize, spot: Spot) {
        let from = [spot[0] - 40, spot[1]];
        self.stand(who, from);
        let eye = self.on_floor(from) + Vec3::Y * EYE;
        let to = self
            .on_floor(spot)
            .with_y(ITEM_Z as f32 * METRES_PER_MAP_UNIT)
            - eye;
        let camera = &mut self.app(who).camera;
        camera.yaw = f32::atan2(-to.x, -to.z);
        camera.pitch = f32::atan2(to.y, to.with_y(0.0).length()).clamp(-FRAC_PI_2, FRAC_PI_2);
        self.frames(ROUND_TRIP);
    }

    fn set_key(&mut self, who: usize, key: KeyCode, down: bool) {
        let session = self.app(who).session.as_mut().unwrap();
        session.device_family.note_keyboard_mouse();
        session.input_system.handle_keyboard_event(key, down);
    }

    /// `who` taps `key`, and everybody has heard what came of it.
    fn tap(&mut self, who: usize, key: KeyCode) {
        self.hold_key(who, key, 4);
    }

    /// [`Self::tap`], let go of after `frames`.
    fn hold_key(&mut self, who: usize, key: KeyCode, frames: usize) {
        self.set_key(who, key, true);
        self.frames(frames);
        self.set_key(who, key, false);
        self.frames(ROUND_TRIP);
    }

    /// `who` pulls the trigger once.
    fn pull(&mut self, who: usize) {
        for down in [true, false] {
            self.set_trigger(who, down);
            self.frames(4);
        }
        self.frames(ROUND_TRIP);
    }

    fn set_trigger(&mut self, who: usize, down: bool) {
        let session = self.app(who).session.as_mut().unwrap();
        session
            .input_system
            .handle_mouse_button(MouseButton::Left, down);
    }

    /// One notch of `who`'s wheel, away from them.
    fn scroll_up(&mut self, who: usize) {
        let session = self.app(who).session.as_mut().unwrap();
        session
            .input_system
            .handle_mouse_wheel(MouseScrollDelta::LineDelta(0.0, 1.0));
        self.frames(ROUND_TRIP);
    }

    /// What `who`'s own machine has in the slot `name`.
    fn slot(&self, who: usize, name: &str) -> Option<SlotValue> {
        let ctx = script_ctx(self.app_ref(who));
        let table = ctx.slot_table.borrow();
        let record = table.get(name).unwrap_or_else(|| panic!("no `{name}`"));
        record.value.clone()
    }

    #[track_caller]
    fn number(&self, who: usize, name: &str) -> f32 {
        match self.slot(who, name) {
            Some(SlotValue::Number(number)) => number,
            other => panic!("`{name}` is {other:?} for player {who}"),
        }
    }

    #[track_caller]
    fn text(&self, who: usize, name: &str) -> String {
        match self.slot(who, name) {
            Some(SlotValue::String(text) | SlotValue::Enum(text)) => text,
            other => panic!("`{name}` is {other:?} for player {who}"),
        }
    }

    fn flag(&self, who: usize, name: &str) -> bool {
        self.slot(who, name) == Some(SlotValue::Boolean(true))
    }

    /// `kind` and `item` of `who`'s `player.action`.
    fn action(&self, who: usize) -> (String, String) {
        (
            self.text(who, "player.action.kind"),
            self.text(who, "player.action.item"),
        )
    }
}
