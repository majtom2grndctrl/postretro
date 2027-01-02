// The run in play beside the store and the players: the level it is at, and what
// it remembers of each level's items.
// See: context/lib/scripting.md §5 (Durable State Store) · context/lib/items.md §6

use postretro_entities::DataRegistry;
use postretro_foundation::Seat;
use postretro_sim::level_memory::{add_players_drops, forget_for_fresh_start, read_level};
use postretro_sim::scripting::save_files::{
    LedgerDocument, LevelRecord, MapRecord, SeamCheckpointRecord, SlotFile, forget_seat,
};

use super::writer::{SaveInFlight, SaveWrites};
use super::{SaveSlots, SeamLevelStart};
use crate::session::Session;

/// Every save of the run writes this, whatever level is up as it does: a menu's
/// backdrop and a host's level leave it alone.
#[derive(Debug, Default)]
pub(crate) struct LiveRun {
    /// `None` until the run starts a level of the mod's catalog.
    pub(super) level: Option<LevelRecord>,
    /// One per level that has anything to remember.
    pub(super) maps: Vec<MapRecord>,
    playing: Playing,
}

/// Where a save reads the items of the level being played.
#[derive(Debug, Default)]
enum Playing {
    /// No level, or one no run remembers.
    #[default]
    Nothing,
    /// The record the run entered it with, since not all of that is back in it
    /// yet. Only what its players dropped there since is added.
    Arriving(MapRecord),
    /// The level of this catalog id, which holds all that the run remembers of it.
    Whole(String),
}

impl LiveRun {
    /// The run as its file holds it.
    pub(super) fn of(document: &LedgerDocument) -> Self {
        Self {
            level: document.level.clone(),
            maps: document.maps.clone(),
            playing: Playing::Nothing,
        }
    }

    /// A run that has done nothing yet, at `catalog_id`.
    fn new_at(catalog_id: &str) -> Self {
        Self {
            level: Some(at_its_start(catalog_id)),
            ..Self::default()
        }
    }

    /// What the run remembers of `catalog_id`'s items.
    pub(crate) fn map(&self, catalog_id: &str) -> Option<&MapRecord> {
        self.maps.iter().find(|map| map.catalog_id == catalog_id)
    }

    /// The run starts `catalog_id` afresh, through `seam` if it crossed one.
    pub(super) fn start_level(
        &mut self,
        catalog_id: &str,
        seam: Option<SeamLevelStart>,
        data: &DataRegistry,
    ) {
        let mut level = at_its_start(catalog_id);
        if let Some(SeamLevelStart { name, pose }) = seam {
            level.checkpoint = Some(name);
            level.seam = Some(SeamCheckpointRecord { pose });
        }
        self.level = Some(level);
        for map in &mut self.maps {
            if map.catalog_id == catalog_id {
                forget_for_fresh_start(map, data);
            }
        }
        self.maps.retain(|map| !map.is_empty());
    }

    /// The run reaches checkpoint `name` of `catalog_id`.
    pub(crate) fn reach_checkpoint(&mut self, catalog_id: &str, name: &str) {
        self.level = Some(LevelRecord {
            checkpoint: Some(name.to_owned()),
            ..at_its_start(catalog_id)
        });
    }

    /// `catalog_id`'s level now holds what the run remembers of it. `None` for a
    /// level no run remembers.
    pub(crate) fn play(&mut self, catalog_id: Option<String>) {
        self.playing = catalog_id.map_or(Playing::Nothing, Playing::Whole);
    }

    /// Players act in `catalog_id`'s level before it holds all that the run
    /// remembers of it. `None` for a level no run remembers.
    pub(crate) fn arrive(&mut self, catalog_id: Option<String>) {
        self.playing = catalog_id.map_or(Playing::Nothing, |catalog_id| {
            let entered_with = self.map(&catalog_id).cloned();
            Playing::Arriving(entered_with.unwrap_or_else(|| MapRecord {
                catalog_id,
                ..MapRecord::default()
            }))
        });
    }

    fn remember(&mut self, map: MapRecord) {
        self.maps.retain(|old| old.catalog_id != map.catalog_id);
        if !map.is_empty() {
            self.maps.push(map);
        }
    }
}

fn at_its_start(catalog_id: &str) -> LevelRecord {
    LevelRecord {
        catalog_id: catalog_id.to_owned(),
        checkpoint: None,
        seam: None,
    }
}

impl SaveSlots {
    pub(crate) fn live_run(&self) -> &LiveRun {
        &self.live_run
    }

    /// The run in play is a new one, at `catalog_id`.
    pub(crate) fn start_new_run(&mut self, catalog_id: &str) {
        self.live_run = LiveRun::new_at(catalog_id);
    }

    pub(crate) fn live_run_mut(&mut self) -> &mut LiveRun {
        &mut self.live_run
    }

    /// `seat` is released: forget what its player took and dropped, on every
    /// level.
    pub(crate) fn forget_seat(&mut self, seat: Seat) {
        if let Playing::Arriving(entered_with) = &mut self.live_run.playing {
            entered_with.forget_seat(seat);
        }
        for maps in self.remembered_maps() {
            forget_seat(maps, seat);
        }
    }

    /// The player known by `seat` is `character`: what they took and dropped is
    /// the character's, on every level.
    pub(crate) fn recognize_seat(&mut self, seat: Seat, character: [u8; 16]) {
        if let Playing::Arriving(entered_with) = &mut self.live_run.playing {
            entered_with.recognize_seat(seat, character);
        }
        for map in self.remembered_maps().flatten() {
            map.recognize_seat(seat, character);
        }
    }

    /// The levels as the run remembers them, and as every save does: one read back
    /// in this process brings back with the run whom it knows by their seat.
    fn remembered_maps(&mut self) -> impl Iterator<Item = &mut Vec<MapRecord>> {
        let saved = self.runs.iter_mut().filter_map(|slot| match slot {
            SlotFile::Occupied(document) => Some(&mut **document),
            SlotFile::Empty | SlotFile::Unreadable => None,
        });
        let in_flight = self.in_flight.as_mut().and_then(SaveInFlight::writes_mut);
        let unwritten = [self.owed.as_deref_mut(), in_flight];
        let unwritten = unwritten
            .into_iter()
            .flatten()
            .filter_map(SaveWrites::run_mut);
        let documents = saved.chain(unwritten).map(|document| &mut document.maps);
        std::iter::once(&mut self.live_run.maps).chain(documents)
    }
}

/// Bring what the run remembers of the level being played up to the level as it
/// is now.
pub(crate) fn remember_level(session: &mut Session) {
    let ctx = &session.scripting.script_ctx;
    let registry = ctx.registry.borrow();
    let map = match &session.saves.live_run.playing {
        Playing::Nothing => return,
        Playing::Arriving(entered_with) => {
            let mut map = entered_with.clone();
            add_players_drops(&mut map, &registry, &session.touch_system);
            map
        }
        Playing::Whole(catalog_id) => read_level(
            catalog_id.clone(),
            &registry,
            &session.touch_system,
            &ctx.data_registry.borrow(),
            &ctx.slot_table.borrow(),
        ),
    };
    drop(registry);
    session.saves.live_run.remember(map);
}

/// [`remember_level`] for the last time: the level ends.
pub(crate) fn remember_level_left(session: &mut Session) {
    remember_level(session);
    session.saves.live_run.play(None);
}
