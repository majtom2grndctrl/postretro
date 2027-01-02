//! A game that saves its runs, over compiled levels: played from its frontend
//! through Continue, a quit and a crash.
//! See: context/lib/testing_guide.md · context/lib/scripting.md §5

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use postretro_entities::SystemReactionCommand;
use postretro_entities::reactions::system_commands::{FireOrigin, MachineSource};
use postretro_entities::slot_table::SlotValue;
use postretro_foundation::{ModMapEntry, Seat};
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::store_identity::StoreIdentityLedger;
use postretro_sim::scripting::save_files::{
    LedgerDocument, MapRecord, SaveDir, SeatRecord, read_document,
};

use super::item_level_fixture_tests::install;
use super::level_host::Level;
use super::lifecycle::session_membership::LeaveCause;
use super::{BootState, LevelRequest, LevelSource, LoopExit};
use crate::netcode::SeatTable;
use crate::session::saves::test_fixtures::{MOD_ID, PLAYER, present_frontend};

/// No load here is the one the process boots with.
struct NoExit;

impl LoopExit for NoExit {
    fn exit(&self) {
        panic!("a level that fails to load mid-game ends no process");
    }
}

fn origin() -> FireOrigin {
    FireOrigin::EveryMachine(MachineSource::OwnState)
}

fn source() -> String {
    "named:test".into()
}

/// Makes one level, as often as it is loaded.
type MakesLevel = Box<dyn Fn() -> LevelWorld>;

/// What a game is made of, for it to start again after a crash.
pub(super) struct Game {
    /// The mod's bundled start script.
    pub(super) source: String,
    /// Its catalog: a level's id, and the level.
    pub(super) levels: Vec<(&'static str, MakesLevel)>,
    /// The `persist: "run"` slots of its stores.
    pub(super) run_slots: &'static [&'static str],
}

impl Game {
    /// The process starts, saving to `dir`, and stands at its frontend.
    pub(super) fn boot(&self, dir: &Path) -> Playing<'_> {
        let mut level = install(&self.source, self.levels[0].1());
        let app = &mut level.app;
        app.unload_level();
        let session = app.session.as_mut().unwrap();
        session.data_dir = Some(dir.to_path_buf());
        session.player_options.player_id = Some(PLAYER);
        session.seat_table.get_or_insert_with(SeatTable::local_only);
        let persisted: BTreeSet<String> = {
            let slots = level.ctx.slot_table.borrow();
            let persisted = slots.iter().filter(|(_, slot)| slot.schema.persist);
            persisted.map(|(name, _)| name.to_owned()).collect()
        };
        let mut ledger = StoreIdentityLedger::empty();
        for name in &persisted {
            ledger.slots.insert(name.clone(), format!("k-{name}"));
        }
        let runtime = &mut session.scripting.script_runtime;
        runtime.commit_mod_identity_for_test(MOD_ID, "1");
        runtime.commit_store_identity_for_test(ledger, persisted);
        let run_slots = self.run_slots.iter().map(|name| (*name).to_string());
        runtime.commit_run_scoped_slots_for_test(run_slots.collect());
        let mut data = level.ctx.data_registry.borrow_mut();
        data.maps = self
            .levels
            .iter()
            .map(|(id, _)| ModMapEntry {
                id: (*id).into(),
                path: format!("maps/{id}-never-read.prl"),
                name: (*id).into(),
                tags: Vec::new(),
                loading_tree: Vec::new(),
            })
            .collect();
        drop(data);
        crate::session::saves::boot_restore(session);
        session.state_store_lifecycle.mark_restore_completed();
        present_frontend(app);
        Playing {
            level,
            game: self,
            dir: dir.to_path_buf(),
        }
    }

    /// [`Self::boot`], a character made and run 0 begun at the first level.
    pub(super) fn begin(&self, dir: &Path) -> Playing<'_> {
        let mut playing = self.boot(dir);
        if playing.declares_slots() {
            playing.verb(SystemReactionCommand::CreateCharacter {
                index: 0,
                name: Some("Vex".into()),
                dispatch_source: source(),
                origin: origin(),
            });
            playing.new_run(0);
        } else {
            playing.go(self.levels[0].0);
        }
        playing
    }
}

/// A [`Game`] as its process runs it.
pub(super) struct Playing<'g> {
    pub(super) level: Level,
    game: &'g Game,
    dir: PathBuf,
}

impl Playing<'_> {
    fn declares_slots(&self) -> bool {
        self.level
            .app
            .session
            .as_ref()
            .unwrap()
            .saves
            .declares_slots()
    }

    /// One frame, and the system commands its reactions asked for.
    pub(super) fn frame(&mut self) {
        self.level.frame();
        self.level.app.dispatch_system_commands();
    }

    pub(super) fn run(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame();
        }
    }

    fn verb(&mut self, verb: SystemReactionCommand) {
        self.level.app.handle_save_verb(verb);
    }

    pub(super) fn new_run(&mut self, index: usize) {
        let map = self.game.levels[0].0;
        self.verb(SystemReactionCommand::NewRun {
            index,
            map: map.into(),
            dispatch_source: source(),
            origin: origin(),
        });
        self.arrive(map);
    }

    /// Run 0 again, in whatever level it is at.
    pub(super) fn resume(&mut self) {
        let at = self.ask_to_continue();
        self.arrive(&at);
    }

    /// Press Continue for run 0, its level not loaded yet. Where it is at.
    pub(super) fn ask_to_continue(&mut self) -> String {
        self.verb(SystemReactionCommand::ContinueRun {
            index: 0,
            dispatch_source: source(),
            origin: origin(),
        });
        let asked = self.level.app.level_requests.iter().find_map(|request| {
            let LevelRequest::Load(LevelSource::Catalog(id)) = request else {
                return None;
            };
            Some(id.clone())
        });
        asked.expect("Continue asked for its level")
    }

    fn ask_for(&mut self, next: LevelSource) {
        let session = self.level.app.session.as_mut().unwrap();
        session.modal_stack.clear_pushed();
        self.level
            .app
            .enqueue_level_request(LevelRequest::Load(next));
    }

    /// Change levels to `id`.
    pub(super) fn go(&mut self, id: &str) {
        self.ask_for(LevelSource::Catalog(id.into()));
        self.arrive(id);
    }

    /// Leave for `next`, which is never there: the level start saves.
    pub(super) fn leave_for(&mut self, next: LevelSource) {
        self.ask_for(next);
        self.level.app.drain_level_requests();
    }

    /// The level being loaded fails to, which lands at the menu.
    pub(super) fn fail_to_load(&mut self) {
        let app = &mut self.level.app;
        app.finish_level_failure("prl parse failed".into(), &NoExit);
        assert!(!app.level_load_in_flight());
    }

    pub(super) fn restart(&mut self) {
        let at = self.level.level_id.clone().unwrap();
        let restart = SystemReactionCommand::RestartLevel {
            dispatch_source: source(),
        };
        self.level.ctx.system_commands.push(restart);
        self.level.app.dispatch_system_commands();
        self.arrive(&at);
    }

    /// Go through with the change to `id` just asked for: the level start saves,
    /// then the level stands there, its first tick run.
    pub(super) fn arrive(&mut self, id: &str) {
        self.level.app.drain_level_requests();
        self.level.level_id = Some(id.to_owned());
        self.level.reinstall(self.game.level(id));
        self.run(2);
    }

    pub(super) fn checkpoint(&mut self, name: &str) {
        self.verb(SystemReactionCommand::Checkpoint {
            name: name.into(),
            dispatch_source: source(),
            origin: origin(),
        });
    }

    pub(super) fn save_run(&mut self) {
        self.verb(SystemReactionCommand::SaveRun {
            dispatch_source: source(),
            origin: origin(),
        });
    }

    pub(super) fn delete_character(&mut self, index: usize) {
        self.verb(SystemReactionCommand::DeleteCharacter {
            index,
            dispatch_source: source(),
            origin: origin(),
        });
    }

    pub(super) fn quit_to_menu(&mut self) {
        let app = &mut self.level.app;
        app.navigate_to_frontend();
        app.drain_level_requests();
        app.drain_level_requests();
        assert!(app.at_frontend());
    }

    /// Join another player's game from the menu, and leave it again.
    pub(super) fn join_and_return(&mut self) {
        let app = &mut self.level.app;
        assert!(app.join_from_frontend(([127, 0, 0, 1], 9).into()));
        assert!(app.leave_session(LeaveCause::Own));
        app.drain_level_requests();
        assert!(app.at_frontend());
    }

    /// The mod's level `id` runs behind the menu, its player in it.
    pub(super) fn show_behind_the_menu(&mut self, id: &str) {
        let world = self.game.level(id);
        self.level.level_id = None;
        self.level.reinstall(world);
        let app = &mut self.level.app;
        app.boot_state = BootState::Running;
        app.active_level_source = Some(LevelSource::Catalog(id.into()));
        app.backdrop_installed = true;
        app.note_level_plays();
        self.run(2);
        assert!(self.level.app.at_frontend());
    }

    /// The process ends with nothing more saved, and starts again.
    pub(super) fn crash(self) -> Self {
        let Self { level, game, dir } = self;
        drop(level);
        game.boot(&dir)
    }

    /// The process exits cleanly, and starts again.
    pub(super) fn exit(mut self) -> Self {
        self.level.app.leave_end_and_save_for_exit();
        self.crash()
    }

    pub(super) fn files(&self) -> SaveDir {
        SaveDir::new(&self.dir, MOD_ID)
    }

    pub(super) fn run_file(&self) -> LedgerDocument {
        let run = read_document(&self.files().run_path(0)).unwrap();
        run.expect("the run has a file")
    }

    /// What run 0's file remembers of level `id`.
    pub(super) fn saved_map(&self, id: &str) -> MapRecord {
        let maps = self.run_file().maps;
        let found = maps.into_iter().find(|map| map.catalog_id == id);
        found.unwrap_or_default()
    }

    pub(super) fn character_file(&self) -> SeatRecord {
        let file = read_document(&self.files().character_path(0)).unwrap();
        file.expect("the character has a file").seats.remove(0)
    }

    /// Where the next write of `file` goes first: a directory there fails it.
    pub(super) fn block_writes_of(&self, file: PathBuf) {
        std::fs::create_dir(staged(file)).unwrap();
    }

    pub(super) fn let_writes_of(&self, file: PathBuf) {
        std::fs::remove_dir(staged(file)).unwrap();
    }

    /// The value of slot `name`, seat 0's for a per-player one.
    pub(super) fn slot(&self, name: &str) -> f32 {
        let slots = self.level.ctx.slot_table.borrow();
        let slot = slots.get(name).unwrap();
        let value = match slot.schema.per_owner {
            true => slot.per_seat_value(Seat(0)).cloned(),
            false => slot.value.clone(),
        };
        match value.or_else(|| slot.schema.default.clone()) {
            Some(SlotValue::Number(value)) => value,
            other => panic!("{name} holds {other:?}"),
        }
    }
}

impl Game {
    fn level(&self, id: &str) -> LevelWorld {
        let level = self.levels.iter().find(|(name, _)| *name == id);
        level.expect("a level of the catalog").1()
    }
}

fn staged(file: PathBuf) -> PathBuf {
    let mut staged = file.into_os_string();
    staged.push(".tmp");
    staged.into()
}
