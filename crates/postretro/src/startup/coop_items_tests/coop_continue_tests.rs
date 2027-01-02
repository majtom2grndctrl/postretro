//! A host who plays a run of their own, quits to their menu and continues it
//! for whoever joins again.

use std::path::Path;

use postretro_entities::SystemReactionCommand;
use postretro_entities::reactions::system_commands::{FireOrigin, MachineSource};
use postretro_sim::scripting::save_files::{SaveDir, TakerRecord, read_document};

use super::coop_dropped_weapon_tests::drop_here;
use super::coop_per_player_point_tests::visit;
use super::*;
use crate::session::role_state::SessionRole;
use crate::session::saves::test_fixtures::present_frontend;

const BOX: Spot = [288, 0];

fn origin() -> FireOrigin {
    FireOrigin::EveryMachine(MachineSource::OwnState)
}

fn source() -> String {
    "named:test".into()
}

/// The player at `app`'s menu makes the character they play from now on.
pub(super) fn make_a_character(app: &mut App) {
    app.handle_save_verb(SystemReactionCommand::CreateCharacter {
        index: 0,
        name: Some("Vex".into()),
        dispatch_source: source(),
        origin: origin(),
    });
    let saves = &app.session.as_ref().unwrap().saves;
    assert!(saves.selected_character().is_some());
}

impl Coop {
    /// A host alone in a new run on `map`, saved in `dir`, playing the mod
    /// `source` is.
    fn hosting_a_run(source_ts: String, map: RoomMap, dir: &Path) -> Self {
        LEVEL.set(map.compile_bytes());
        let mut app = seam_app();
        run_mod(&mut app, &source_ts);
        let session = app.session.as_mut().unwrap();
        session.data_dir = Some(dir.to_path_buf());
        crate::session::saves::boot_restore(session);
        session.state_store_lifecycle.mark_restore_completed();
        present_frontend(&mut app);
        make_a_character(&mut app);
        assert!(app.host_from_frontend(0));
        app.handle_save_verb(SystemReactionCommand::NewRun {
            index: 0,
            map: SOURCE.into(),
            dispatch_source: source(),
            origin: origin(),
        });
        let mut coop = Self {
            party: Party::hosted_from_the_menu(app, the_level),
            friends: Vec::new(),
            source: source_ts,
            floor: 0.0,
            now: 0.0,
            clock: Arc::default(),
        };
        coop.until("the host plays", |coop| coop.plays(HOST));
        coop.frames(30);
        coop.floor = coop.position(HOST).y;
        coop
    }

    /// The host quits to their menu, which ends the session for everyone, then
    /// hosts another and continues their run. Nobody has joined it.
    #[track_caller]
    fn quit_and_continue(self) -> Self {
        let Self {
            party,
            mut friends,
            source: source_ts,
            floor,
            now,
            clock,
        } = self;
        let mut app = party.relay.app;
        app.quit_to_menu();
        app.drain_level_requests();
        app.drain_level_requests();
        assert!(app.at_frontend());

        let all_left = |friends: &[Friend]| {
            friends
                .iter()
                .all(|friend| friend.guest.view.app.session_role() == SessionRole::SinglePlayer)
        };
        for _ in 0..PATIENCE {
            if all_left(&friends) {
                break;
            }
            app.pump_closing_host_transport(Duration::from_secs_f64(FRAME_S));
            for friend in &mut friends {
                friend.guest.view.app.net_poll_and_apply(FRAME_S as f32);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(all_left(&friends), "every guest heard the session end");

        assert!(app.host_from_frontend(0));
        app.handle_save_verb(SystemReactionCommand::ContinueRun {
            index: 0,
            dispatch_source: source(),
            origin: origin(),
        });
        let mut coop = Self {
            party: Party::hosted_from_the_menu(app, the_level),
            friends,
            source: source_ts,
            floor,
            now,
            clock,
        };
        coop.until("the host plays on", |coop| coop.plays(HOST));
        coop
    }

    fn stand_aside(&mut self) {
        for who in 0..=self.friends.len() {
            self.stand(who, ASIDE[who]);
        }
        self.frames(ROUND_TRIP);
    }
}

/// A mod that keeps what each player took and dropped for the run, and a level
/// with a box for each at [`BOX`].
fn kept_for_each() -> (String, RoomMap) {
    let mut map = room();
    let keys = [("per_player", "1"), ("keep_taken", "1")];
    add_point(&mut map, "shell_box", BOX, &keys);
    let source = mod_of(
        "{ loadout: [pistol], slots: 2 }",
        r#"saves: { characterSlots: 1, runSlots: 1, onQuit: "keep" },
           droppedWieldables: { visibleTo: "dropper", keep: "run" }"#,
    );
    (source, map)
}

// The guest without a character had the seat the next such player is given: what
// they took must not count against a stranger.
#[test]
fn after_the_hosts_continue_what_was_taken_and_dropped_is_still_each_players_own() {
    let [host_saves, guest_saves] = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let (source, map) = kept_for_each();
    let mut coop = Coop::hosting_a_run(source, map, host_saves.path());
    let guest = coop.join_saving(None, Some(guest_saves.path().to_path_buf()));
    let nameless = coop.join(None);
    coop.stand_aside();
    for who in [HOST, guest, nameless] {
        visit(&mut coop, who, BOX);
        assert_eq!(coop.carries(who, "shells").0, 8, "player {who}");
    }
    assert!(coop.who_sees("shell_box", BOX).is_empty());
    let lies = drop_here(&mut coop, guest);

    let mut coop = coop.quit_and_continue();
    coop.rejoin(guest);
    coop.rejoin(nameless);
    let newcomer = coop.join(Some(3));
    coop.stand_aside();

    assert_eq!(coop.who_sees("shell_box", BOX), [nameless, newcomer]);
    for who in [HOST, guest, nameless, newcomer] {
        visit(&mut coop, who, BOX);
        assert_eq!(coop.carries(who, "shells").0, 8, "player {who} has one");
    }
    let run = read_document(&SaveDir::new(host_saves.path(), MOD_ID).run_path(0));
    let run = run.unwrap().expect("the run has a file");
    let takers = &run.maps[0].emptied_points[0].takers;
    assert_eq!(takers.len(), 2, "the host and the guest: {takers:?}");
    let by_character = |taker: &TakerRecord| matches!(taker, TakerRecord::Character(_));
    assert!(takers.iter().all(by_character), "{takers:?}");

    assert_eq!(coop.who_sees("pistol", lies), [guest]);
    assert!(coop.arms(guest).is_empty(), "their machine saved them so");
    coop.face(guest, lies);
    coop.tap(guest, KeyCode::KeyE);
    assert_eq!(coop.arms(guest), ["pistol"]);
    assert_eq!(coop.dropped_count(), 0);
}

// A guest who crashed was known by their new seat until the host missed them, and
// by then the run was a level further on.
#[test]
fn whoever_is_given_a_guests_old_seat_number_after_a_continue_has_nothing_of_theirs() {
    let host_saves = tempfile::tempdir().unwrap();
    let (source, map) = kept_for_each();
    let mut coop = Coop::hosting_a_run(source, map, host_saves.path());
    let guest = coop.join(Some(1));
    coop.stand_aside();
    let old = coop.crash_and_rejoin(guest);
    let seat = coop.seat(guest);
    visit(&mut coop, guest, BOX);
    let lies = drop_here(&mut coop, guest);
    coop.go_to(DESTINATION);
    coop.find_dead(old);

    let mut coop = coop.quit_and_continue();
    coop.friends.clear();
    let first = coop.join(Some(3));
    let stranger = coop.join(None);
    assert_eq!(coop.seat(stranger), seat, "the same number");
    coop.go_to(SOURCE);
    assert_eq!(coop.who_sees("shell_box", BOX), [HOST, first, stranger]);
    assert!(coop.who_sees("pistol", lies).is_empty());
    assert_eq!(coop.dropped_count(), 1, "it waits for the guest");
    visit(&mut coop, stranger, BOX);
    assert_eq!(coop.carries(stranger, "shells").0, 8);
}
