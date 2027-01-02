use std::collections::BTreeSet;

use postretro_entities::SystemReactionCommand;
use postretro_entities::reactions::system_commands::{FireOrigin, MachineSource};
use postretro_foundation::{ModMapEntry, Seat};
use postretro_scripting_core::runtime::SavesManifest;
use postretro_scripting_core::store_identity::StoreIdentityLedger;

use super::*;
use crate::netcode::SeatTable;
use crate::session::saves::test_fixtures::{MOD_ID, PLAYER, boot, present_frontend};
use crate::startup::{BootState, LevelRequest, LevelSource};

const SEEN: [&str; 4] = ["cash", "opened", "sold", "denied"];

/// The vault's level and another, in a game that saves its runs to `dir`, with
/// a character chosen at the frontend.
fn saving_shop(dir: &std::path::Path) -> Shop {
    let mut shop = Shop::open("openVault", false);
    let app = &mut shop.level.app;
    app.unload_level();
    let session = app.session.as_mut().unwrap();
    session.data_dir = Some(dir.to_path_buf());
    session.player_options.player_id = Some(PLAYER);
    session.seat_table.get_or_insert_with(SeatTable::local_only);
    let slot = || BTreeSet::from(["vault.open".to_string()]);
    let mut ledger = StoreIdentityLedger::empty();
    ledger.slots.insert("vault.open".into(), "k-vault".into());
    let runtime = &mut session.scripting.script_runtime;
    runtime.commit_mod_identity_for_test(MOD_ID, "1");
    runtime.commit_store_identity_for_test(ledger, slot());
    runtime.commit_run_scoped_slots_for_test(slot());
    for id in ["vault", "hall"] {
        let entry = ModMapEntry {
            id: id.into(),
            path: format!("maps/{id}-never-read.prl"),
            name: id.into(),
            tags: Vec::new(),
            loading_tree: Vec::new(),
        };
        shop.level.ctx.data_registry.borrow_mut().maps.push(entry);
    }
    let saves = SavesManifest {
        character_slots: 1,
        run_slots: 2,
    };
    boot(app, Some(saves));
    present_frontend(app);
    app.handle_save_verb(SystemReactionCommand::CreateCharacter {
        index: 0,
        name: Some("Vex".into()),
        dispatch_source: "named:test".into(),
        origin: FireOrigin::EveryMachine(MachineSource::OwnState),
    });
    shop
}

impl Shop {
    /// Go through with the level change just asked for, into `id`. The player
    /// arrives with 900 cash and nothing heard.
    fn arrive(&mut self, id: &str) {
        let asked = self.level.app.level_requests.iter().any(
            |request| matches!(request, LevelRequest::Load(LevelSource::Catalog(to)) if to == id),
        );
        assert!(asked, "a change to `{id}` was asked for");
        self.level.app.drain_level_requests();
        let plate = if id == "vault" { "openVault" } else { "vend" };
        self.level.reinstall(level_with(plate, false));
        let app = &mut self.level.app;
        app.boot_state = BootState::Running;
        app.active_level_source = Some(LevelSource::Catalog(id.into()));
        {
            let session = app.session.as_mut().unwrap();
            let mut registry = self.level.ctx.registry.borrow_mut();
            let seats = session.seat_table.as_mut().unwrap();
            seats.bind_pawn(&mut registry, Seat(0), self.level.pawn);
            session.session_players.begin_level(
                true,
                Some(seats),
                None,
                &registry,
                &mut self.level.ctx.slot_table.borrow_mut(),
            );
        }
        for (resource, count) in [("cash", 900), ("opened", 0), ("sold", 0), ("denied", 0)] {
            self.hold(resource, count);
        }
        self.level.run(5);
    }

    fn load(&mut self, id: &str) {
        let source = LevelSource::Catalog(id.into());
        let app = &mut self.level.app;
        app.enqueue_level_request(LevelRequest::Load(source));
        self.arrive(id);
    }

    fn quit_to_menu(&mut self) {
        let app = &mut self.level.app;
        app.navigate_to_frontend();
        app.drain_level_requests();
        app.drain_level_requests();
        assert!(app.at_frontend());
    }

    fn new_run(&mut self, index: usize) {
        let verb = SystemReactionCommand::NewRun {
            index,
            map: "vault".into(),
            dispatch_source: "named:test".into(),
            origin: FireOrigin::EveryMachine(MachineSource::OwnState),
        };
        self.level.app.handle_save_verb(verb);
        self.arrive("vault");
    }

    fn finds_the_vault_open_and_pays_nothing(&mut self, after: &str) {
        assert_eq!(self.counts(SEEN), [900, 1, 0, 0], "{after}");
        self.step_on();
        assert_eq!(self.counts(SEEN), [900, 1, 0, 1], "{after}");
    }

    fn finds_the_vault_shut_and_pays(&mut self) {
        assert_eq!(self.counts(SEEN), [900, 0, 0, 0]);
        self.step_on();
        assert_eq!(self.counts(SEEN), [400, 1, 1, 0]);
    }
}

#[test]
fn a_paid_door_stays_open_for_its_run_and_a_new_run_sells_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut shop = saving_shop(dir.path());
    shop.new_run(0);
    shop.finds_the_vault_shut_and_pays();

    let restart = SystemReactionCommand::RestartLevel {
        dispatch_source: "named:test".into(),
    };
    shop.level.ctx.system_commands.push(restart);
    shop.level.app.dispatch_system_commands();
    shop.arrive("vault");
    shop.finds_the_vault_open_and_pays_nothing("restartLevel");

    shop.load("hall");
    shop.load("vault");
    shop.finds_the_vault_open_and_pays_nothing("leaving and returning");

    shop.quit_to_menu();
    shop.new_run(1);
    shop.finds_the_vault_shut_and_pays();

    // The other run again, from its file: the vault in memory is the new run's.
    shop.quit_to_menu();
    shop.level
        .ctx
        .slot_table
        .borrow_mut()
        .get_mut("vault.open")
        .unwrap()
        .write_value(None);
    let verb = SystemReactionCommand::ContinueRun {
        index: 0,
        dispatch_source: "named:test".into(),
        origin: FireOrigin::EveryMachine(MachineSource::OwnState),
    };
    shop.level.app.handle_save_verb(verb);
    shop.arrive("vault");
    shop.finds_the_vault_open_and_pays_nothing("Continue");
}

#[test]
fn a_paid_door_opens_once_and_by_itself_on_return_with_nobody_paying_again() {
    let mut shop = Shop::open("openVault", false);
    let seen = ["cash", "opened", "sold", "denied"];
    shop.hold("cash", 900);
    shop.step_on();
    assert_eq!(shop.counts(seen), [400, 1, 1, 0]);

    shop.hold("cash", 900);
    shop.step_on();
    assert_eq!(shop.counts(seen), [900, 1, 1, 1], "it is open already");

    // The level again: the door's own event opens it, unpaid.
    shop.level.reinstall(level_with("openVault", false));
    for resource in ["opened", "sold", "denied"] {
        shop.hold(resource, 0);
    }
    shop.hold("cash", 900);
    shop.level.run(5);
    assert_eq!(shop.counts(seen), [900, 1, 0, 0]);
    shop.step_on();
    assert_eq!(shop.counts(seen), [900, 1, 0, 1]);
}
