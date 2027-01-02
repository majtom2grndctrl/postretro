// A save of the run, the character and the world as they are now: the entry
// point a quit, a checkpoint and `saveRun` share.
// See: context/lib/scripting.md §5 · context/lib/networking.md §Role model

use super::Session;
use super::saves::{
    SavePoint, collect_character_record, collect_world_and_run, publish_save_rows,
    return_run_to_its_file, write_owed_save,
};
use crate::scripting::state_persistence::PersistedState;
use postretro_sim::scripting::save_files::{LedgerDocument, SeatRecord};

/// The selected character, the world and the run as they were on one frame.
#[derive(Debug)]
pub(crate) struct ProgressToSave {
    pub(super) character: Option<SeatRecord>,
    pub(super) world: LedgerDocument,
    pub(super) run: LedgerDocument,
}

/// `None` when nothing may be collected yet: see [`save_progress`].
pub(crate) fn collect_progress(session: &Session) -> Option<ProgressToSave> {
    if !session.state_store_lifecycle.can_collect() {
        return None;
    }
    let character = collect_character_record(session);
    let (world, run) = collect_world_and_run(session);
    Some(ProgressToSave {
        character,
        world,
        run,
    })
}

/// Collect the run's live state, the selected character and the world slots, then
/// write what `point` writes of them. A quit that leaves something of the run
/// unsaved, by the mod's rule or for want of a disk, takes the run and its
/// character back to their files. Returns the state saved, or the state it is
/// back to: what a join rebases on. `None` when nothing may be collected yet:
/// before declarations commit and the boot restore completes, the store holds
/// defaults that could replace a valid file. With persistence unavailable the
/// state is still collected, and only the writes are skipped. Only the host or
/// single player calls this; a connected client saves its character alone.
pub(crate) fn save_progress(session: &mut Session, point: SavePoint) -> Option<PersistedState> {
    write_owed_save(session);
    let progress = collect_progress(session)?;
    let state = PersistedState::from_ledger(
        Some(&progress.world),
        Some(&progress.run),
        progress.character.as_ref(),
    );
    if !session.state_store_lifecycle.can_save() {
        return Some(state);
    }
    let quits = matches!(point, SavePoint::Quit);
    session.saves.save_progress(progress, point);
    publish_save_rows(session);
    if quits && session.saves.quit_goes_back() {
        return_run_to_its_file(session);
        return session.persisted_state.clone();
    }
    Some(state)
}
