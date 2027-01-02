// Character, world and run save slots: what is on disk, what is selected, and the run in play.
// See: context/lib/scripting.md §5 (Durable State Store) · context/lib/networking.md §Session-state ledger

mod boot;
mod live_run;
mod rows;
mod save_points;
mod store;
mod writer;

#[cfg(test)]
pub(crate) mod test_fixtures;
#[cfg(test)]
mod tests;

pub(crate) use boot::{BootInputs, load_save_slots};
pub(crate) use live_run::{remember_level, remember_level_left};
pub(crate) use rows::publish_save_rows;
pub(crate) use save_points::{
    SavePoint, SeamLevelStart, end_run_at_frontend, owe_save_on_level_start,
    return_run_to_its_file, save_on_frontend_entry, save_on_level_start, step_owed_save,
    write_owed_save,
};
#[cfg(test)]
pub(crate) use store::boot_restore_with;
pub(crate) use store::{
    boot_restore, collect_character_record, collect_world_and_run, reload_store,
    set_seat_zero_from_selection,
};
use writer::{RunWrite, SlotKey, SlotWrite};

use postretro_combat_model::CarriedState;
use postretro_scripting_core::runtime::{OnQuit, SavesManifest};
use postretro_sim::scripting::save_files::{
    LedgerDocument, SaveDir, SeatRecord, Selection, SlotFile, write_document, write_selection,
};
use postretro_sim::scripting::state_persistence::{PersistedState, decode_player_claim_id};

/// A mod's save slots as this process holds them. Every file write goes
/// through here, so an unreadable slot is never written.
#[derive(Debug, Default)]
pub(crate) struct SaveSlots {
    dir: Option<SaveDir>,
    /// The mod's `saves` block. One that declares no slots gets one character
    /// and one run, selected and active for the whole process.
    declared: SavesManifest,
    characters: Vec<SlotFile>,
    runs: Vec<SlotFile>,
    world: Option<SlotFile>,
    selection: Selection,
    /// A run is active from Continue or `newRun` until the frontend is entered
    /// again; always, for a mod that declares no slots.
    run_active: bool,
    /// What a save of the run writes beside the store's run slots.
    live_run: live_run::LiveRun,
    /// The run's last save did not reach its file, which so lacks something of
    /// the run. Until a save gets there, or the run is its file's again, its
    /// character is not written.
    run_unsaved: bool,
    /// The catalog id Continue's level load is arriving at, until its level
    /// start writes the run.
    continue_arrival: Option<String>,
    /// Continue or `newRun` queued its level: every later save verb is
    /// refused until the frontend is entered again.
    run_load_queued: bool,
    /// The checkpoint whose spawn set arrival, respawn and late joiners use
    /// in the current level; `None` is the level-start set.
    spawn_checkpoint: Option<String>,
    /// `spawn_checkpoint` is a level seam's name, from a crossing or Continue
    /// from one: with no spawn keyed to it, the level-start set applies
    /// without the unknown-checkpoint warning.
    spawn_checkpoint_seam: bool,
    /// The seam pose Continue arrives at, with the catalog id it is for: the
    /// install of that level takes it for seat 0's spawn. Kept here, not as a
    /// seam crossing's arrival, so the unload of a backdrop before Continue's
    /// level installs cannot drop it.
    continue_seam_pose: Option<ContinueSeamPose>,
    /// On a connected client, the loadout its host last returned: what its
    /// character saves carry. `None` keeps the loadout it joined with.
    client_loadout: Option<postretro_sim::scripting::save_files::LoadoutRecord>,
    /// A level start's save not written yet. Every write here writes it first.
    owed: Option<Box<writer::SaveWrites>>,
    /// The one before it, on its way to disk. While it is, no save file is read
    /// or written but by it.
    in_flight: Option<writer::SaveInFlight>,
    /// Characters whose file could not be written, at most one a slot. Their run's
    /// file was, so each is tried again before any other write or reload, and is
    /// read in the place of its file until then.
    unwritten_characters: Vec<SlotWrite>,
    #[cfg(test)]
    pub(crate) writer_gate: Option<writer::WriterGate>,
    /// No thread can be started to write on.
    #[cfg(test)]
    pub(crate) no_writer_thread: bool,
}

impl SaveSlots {
    /// Whether a save directory was loaded for this mod.
    pub(crate) fn is_loaded(&self) -> bool {
        self.dir.is_some()
    }

    /// Whether the mod declared its character and run slots.
    pub(crate) fn declares_slots(&self) -> bool {
        self.declared.slots.is_some()
    }

    /// The mod's `saves.onQuit`, as it was last read.
    pub(crate) fn set_on_quit(&mut self, on_quit: OnQuit) {
        self.declared.on_quit = on_quit;
    }

    /// Whether what a quit just saved leaves the run and its character behind
    /// what they are in memory.
    pub(crate) fn quit_goes_back(&self) -> bool {
        self.quitting_reverts() || self.run_unsaved
    }

    /// Whether quitting now leaves the run and its character as they were last
    /// saved.
    fn quitting_reverts(&self) -> bool {
        self.run_active && self.declared.on_quit == OnQuit::Revert
    }

    pub(crate) fn character_slots(&self) -> &[SlotFile] {
        &self.characters
    }

    pub(crate) fn run_slots(&self) -> &[SlotFile] {
        &self.runs
    }

    pub(crate) fn selection(&self) -> Selection {
        self.selection
    }

    pub(crate) fn run_active(&self) -> bool {
        self.run_active
    }

    pub(crate) fn client_loadout(
        &self,
    ) -> Option<&postretro_sim::scripting::save_files::LoadoutRecord> {
        self.client_loadout.as_ref()
    }

    /// Record the loadout a client's host returned, as a character saves it:
    /// never downed or dead. `None` clears it when the session ends.
    pub(crate) fn set_client_loadout(
        &mut self,
        loadout: Option<postretro_sim::scripting::save_files::LoadoutRecord>,
    ) {
        self.client_loadout =
            loadout.map(postretro_sim::scripting::save_files::LoadoutRecord::for_character_file);
    }

    pub(crate) fn spawn_checkpoint(&self) -> Option<&str> {
        self.spawn_checkpoint.as_deref()
    }

    pub(crate) fn set_spawn_checkpoint(&mut self, checkpoint: Option<String>) {
        self.spawn_checkpoint = checkpoint;
        self.spawn_checkpoint_seam = false;
    }

    /// Make level seam `seam`'s name the spawn checkpoint, marked a seam's.
    pub(crate) fn set_seam_spawn_checkpoint(&mut self, seam: String) {
        self.spawn_checkpoint = Some(seam);
        self.spawn_checkpoint_seam = true;
    }

    /// Whether the spawn checkpoint is a level seam's.
    pub(crate) fn spawn_checkpoint_is_seam(&self) -> bool {
        self.spawn_checkpoint.is_some() && self.spawn_checkpoint_seam
    }

    /// The seam pose Continue arrives at in `catalog_id`, taken once. Any
    /// other level's install drops it.
    pub(crate) fn take_continue_seam_pose(
        &mut self,
        catalog_id: Option<&str>,
    ) -> Option<ContinueSeamPose> {
        self.continue_seam_pose
            .take()
            .filter(|pose| Some(pose.catalog_id.as_str()) == catalog_id)
    }

    /// The seam pose [`Self::take_continue_seam_pose`] would take, unspent.
    pub(crate) fn continue_seam_pose(&self, catalog_id: Option<&str>) -> Option<&ContinueSeamPose> {
        self.continue_seam_pose
            .as_ref()
            .filter(|pose| Some(pose.catalog_id.as_str()) == catalog_id)
    }

    pub(crate) fn set_continue_seam_pose(&mut self, pose: Option<ContinueSeamPose>) {
        self.continue_seam_pose = pose;
    }

    pub(crate) fn clear_continue_arrival(&mut self) {
        self.continue_arrival = None;
    }

    pub(crate) fn run_load_queued(&self) -> bool {
        self.run_load_queued
    }

    pub(crate) fn set_run_load_queued(&mut self, queued: bool) {
        self.run_load_queued = queued;
    }

    pub(crate) fn set_run_active(&mut self, active: bool) {
        // A mod that declares no slots keeps its one run active throughout.
        self.run_active = active || (!self.declares_slots() && self.selected_run().is_some());
    }

    fn selected_index(index: i32, slots: &[SlotFile]) -> Option<usize> {
        usize::try_from(index).ok().filter(|&index| {
            slots
                .get(index)
                .is_some_and(|slot| slot.document().is_some())
        })
    }

    pub(crate) fn selected_character_index(&self) -> Option<usize> {
        Self::selected_index(self.selection.character, &self.characters)
    }

    pub(crate) fn selected_run_index(&self) -> Option<usize> {
        Self::selected_index(self.selection.run, &self.runs)
    }

    /// The selected character's record, as last saved.
    pub(crate) fn selected_character(&self) -> Option<&SeatRecord> {
        let index = self.selected_character_index()?;
        let mut unwritten = self.unwritten_characters.iter();
        let document = unwritten
            .find(|write| write.slot == SlotKey::Character(index))
            .map(|write| &write.document)
            .or_else(|| self.characters[index].document())?;
        document.seats.first()
    }

    /// The selected run's document.
    pub(crate) fn selected_run(&self) -> Option<&LedgerDocument> {
        let index = self.selected_run_index()?;
        self.runs[index].document()
    }

    /// The selected character's claim: the id it joins with and the key its
    /// per-owner rows use.
    pub(crate) fn selected_character_id(&self) -> Option<[u8; 16]> {
        self.selected_character()
            .and_then(|record| decode_player_claim_id(&record.claim))
            .map(|claim| claim.0)
    }

    pub(crate) fn selected_character_name(&self) -> &str {
        self.selected_character()
            .map_or("", |record| record.name.as_str())
    }

    /// The selected character's saved loadout, as seat 0 carries it.
    pub(crate) fn selected_carry(&self) -> Option<CarriedState> {
        let record = self.selected_character()?;
        let mut warnings = Vec::new();
        let carried = record.loadout.to_carried(&mut warnings);
        for warning in warnings {
            log::warn!("[State] character `{}`: {warning}", record.name);
        }
        carried
    }

    pub(crate) fn world_document(&self) -> Option<&LedgerDocument> {
        self.world.as_ref().and_then(SlotFile::document)
    }

    /// The store document `world`, the selected character and, when `with_run`,
    /// the selected run compose into.
    fn store_document(&self, world: Option<&LedgerDocument>, with_run: bool) -> PersistedState {
        PersistedState::from_ledger(
            world,
            self.selected_run().filter(|_| with_run),
            self.selected_character(),
        )
    }

    /// Write the selected character's file, as a guest in another's game does.
    /// Refused, changing nothing, with no selected character or no save directory,
    /// and while its run has something unsaved.
    pub(crate) fn save_selected_character(&mut self, record: SeatRecord) -> bool {
        self.write_owed();
        let write = self.character_write(record, &RunWrite::None);
        self.write_one(write)
    }

    /// Write the world file. An unreadable one is never replaced.
    pub(crate) fn save_world(&mut self, document: LedgerDocument) -> bool {
        self.write_owed();
        let write = self.world_write(document);
        self.write_one(write)
    }

    fn write_one(&mut self, write: Option<SlotWrite>) -> bool {
        let Some(write) = write else {
            return false;
        };
        let written = write_document(&write.path, &write.document);
        self.keep_one(write, Some(written))
    }

    /// The selected character's file with `record` in it, to be written after
    /// `run`. Every write of a character that has played is made here: `None`
    /// where its run has something unsaved that `run` does not save.
    fn character_write(&self, record: SeatRecord, run: &RunWrite) -> Option<SlotWrite> {
        if self.run_unsaved && matches!(run, RunWrite::None) {
            return None;
        }
        let index = self.selected_character_index()?;
        Some(SlotWrite {
            slot: SlotKey::Character(index),
            path: self.dir.as_ref()?.character_path(index),
            document: LedgerDocument {
                seats: vec![record],
                ..self.characters[index].document()?.clone()
            },
        })
    }

    fn world_write(&self, document: LedgerDocument) -> Option<SlotWrite> {
        let path = self.dir.as_ref()?.world_path();
        if matches!(self.world, Some(SlotFile::Unreadable)) {
            warn_unreadable(&path);
            return None;
        }
        Some(SlotWrite {
            slot: SlotKey::World,
            path,
            document,
        })
    }

    /// Store the selection in the mod's save directory.
    pub(crate) fn store_selection(&self) {
        let Some(dir) = self.dir.as_ref() else {
            return;
        };
        let path = dir.selection_path();
        if let Err(error) = write_selection(&path, self.selection) {
            log::warn!("[State] failed to save {}: {error}", path.display());
        }
    }
}

/// Write one slot's document, keeping the in-memory copy in step. An
/// unreadable slot is never overwritten; a failed write warns and keeps the
/// previous copy.
fn write_slot(path: &std::path::Path, slot: &mut SlotFile, document: LedgerDocument) -> bool {
    if matches!(slot, SlotFile::Unreadable) {
        warn_unreadable(path);
        return false;
    }
    match write_document(path, &document) {
        Ok(()) => {
            *slot = SlotFile::Occupied(Box::new(document));
            true
        }
        Err(error) => {
            log::warn!("[State] failed to save {}: {error}", path.display());
            false
        }
    }
}

fn warn_unreadable(path: &std::path::Path) {
    log::warn!(
        "[State] {} cannot be read by this build; not overwriting it",
        path.display()
    );
}

impl SaveSlots {
    /// Record that Continue's own level load is arriving at `catalog_id`: its
    /// level start keeps the run's checkpoint.
    pub(crate) fn mark_continue_arrival(&mut self, catalog_id: &str) {
        self.continue_arrival = Some(catalog_id.to_owned());
    }

    /// Whether this level start, at `catalog_id`, is Continue's own arrival.
    fn take_continue_arrival(&mut self, catalog_id: Option<&str>) -> bool {
        self.continue_arrival
            .take()
            .is_some_and(|arriving| Some(arriving.as_str()) == catalog_id)
    }

    /// The selected run's file with `live` in it, and the save time. Everything
    /// else the file held, unknown sections included, is kept.
    fn run_write(&self, live: LedgerDocument) -> Option<SlotWrite> {
        let index = self.selected_run_index()?;
        let previous = self.selected_run()?.clone();
        let run = previous.run.clone().map(|mut run| {
            run.saved_at = postretro_sim::scripting::save_files::now_unix_seconds();
            run
        });
        let document = LedgerDocument {
            run,
            level: live.level,
            slots: live.slots,
            faction_sentiment: live.faction_sentiment,
            friendly_fire: live.friendly_fire,
            maps: live.maps,
            ..previous
        };
        Some(SlotWrite {
            slot: SlotKey::Run(index),
            path: self.dir.as_ref()?.run_path(index),
            document,
        })
    }
}

/// Continue's seam pose for seat 0, for the level it is in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ContinueSeamPose {
    pub(crate) catalog_id: String,
    pub(crate) seam: String,
    pub(crate) pose: postretro_sim::scripting::save_files::SeamPoseRecord,
}

impl SaveSlots {
    /// Select a character slot, or `None` for none, and store the selection.
    pub(crate) fn select_character(&mut self, index: Option<usize>) {
        self.write_owed();
        self.selection.character = index.map_or(-1, |index| index as i32);
        self.store_selection();
    }

    /// Select a run slot, or `None` for none, and store the selection.
    pub(crate) fn select_run(&mut self, index: Option<usize>) {
        self.write_owed();
        self.selection.run = index.map_or(-1, |index| index as i32);
        if index.is_none() {
            // No run is selected, so none is in play, also for a mod that
            // declares no slots: its save points then write the character and
            // world alone.
            self.run_active = false;
            self.live_run = Default::default();
        }
        self.store_selection();
    }

    /// The character slot holding `claim`, readable.
    pub(crate) fn character_index_for_claim(&self, claim: &str) -> Option<usize> {
        self.characters.iter().position(|slot| {
            slot.document()
                .and_then(|document| document.seats.first())
                .is_some_and(|record| record.claim == claim)
        })
    }

    /// The character claim a run belongs to.
    pub(crate) fn run_character(&self, index: usize) -> Option<&str> {
        self.runs
            .get(index)?
            .document()?
            .run
            .as_ref()
            .map(|run| run.character.as_str())
    }

    /// Write a fresh character into an empty slot.
    pub(crate) fn create_character(&mut self, index: usize, name: String) -> bool {
        self.write_owed();
        let Some(path) = self.dir.as_ref().map(|dir| dir.character_path(index)) else {
            return false;
        };
        let Some(slot) = self.characters.get_mut(index) else {
            return false;
        };
        let claim = postretro_sim::scripting::state_persistence::encode_player_claim_id(
            &postretro_net::wire::PlayerClaimId(boot::random_character_id()),
        );
        write_slot(
            &path,
            slot,
            LedgerDocument {
                seats: vec![SeatRecord {
                    claim,
                    name,
                    ..SeatRecord::default()
                }],
                ..LedgerDocument::default()
            },
        )
    }

    /// Delete a character slot's file, readable or not.
    pub(crate) fn delete_character(&mut self, index: usize) -> bool {
        self.write_owed();
        let Some(path) = self.dir.as_ref().map(|dir| dir.character_path(index)) else {
            return false;
        };
        let deleted = delete_slot_file(&path, &mut self.characters[index]);
        if deleted {
            self.forget_unwritten(SlotKey::Character(index));
        }
        deleted
    }

    /// Delete a run slot's file, readable or not.
    pub(crate) fn delete_run(&mut self, index: usize) -> bool {
        self.write_owed();
        let Some(path) = self.dir.as_ref().map(|dir| dir.run_path(index)) else {
            return false;
        };
        delete_slot_file(&path, &mut self.runs[index])
    }

    /// Write a new run for `claim` into slot `index`, as it is live: just reset,
    /// at the level it starts in.
    pub(crate) fn write_new_run(
        &mut self,
        index: usize,
        claim: String,
        live: LedgerDocument,
    ) -> bool {
        self.write_owed();
        let Some(path) = self.dir.as_ref().map(|dir| dir.run_path(index)) else {
            return false;
        };
        write_slot(
            &path,
            &mut self.runs[index],
            LedgerDocument {
                run: Some(postretro_sim::scripting::save_files::RunRecord {
                    character: claim,
                    saved_at: postretro_sim::scripting::save_files::now_unix_seconds(),
                }),
                ..live
            },
        )
    }
}

fn delete_slot_file(path: &std::path::Path, slot: &mut SlotFile) -> bool {
    match postretro_sim::scripting::save_files::delete_slot(path) {
        Ok(()) => {
            *slot = SlotFile::Empty;
            true
        }
        Err(error) => {
            log::warn!("[State] failed to delete {}: {error}", path.display());
            false
        }
    }
}
