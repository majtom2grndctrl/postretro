// Save points: level starts and frontend entry write the run, the character and the world.
// See: context/lib/scripting.md §5 (Durable State Store)

use std::fmt;

use super::writer::{RunWrite, SaveWrites};
use super::{SaveSlots, publish_save_rows, reload_store, set_seat_zero_from_selection};
use crate::session::Session;
use crate::session::progress_save::{ProgressToSave, collect_progress, save_progress};

/// What a save is for.
#[derive(Debug, Clone)]
pub(crate) enum SavePoint {
    LevelStart,
    Checkpoint(String),
    SaveRun,
    /// The menu, a join, the exit or a suspend.
    Quit,
}

impl fmt::Display for SavePoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LevelStart => f.write_str("at this level start"),
            Self::Checkpoint(name) => write!(f, "at checkpoint `{name}`"),
            Self::SaveRun => f.write_str("at `saveRun`"),
            Self::Quit => f.write_str("as its player quit"),
        }
    }
}

/// A level start on the host or in single player, after the level-change
/// harvest and before the next level installs. An active run writes first,
/// naming the destination, so a crash between the writes resumes the
/// destination with the earlier gear rather than the earlier level with the
/// later gear; then the character, then the world. A destination with no
/// catalog id (a path load) leaves the run at the level it was at.
pub(crate) fn save_on_level_start(
    session: &mut Session,
    destination: Option<&str>,
    seam: Option<SeamLevelStart>,
) {
    session.saves.owed = collect_on_level_start(session, destination, seam);
    write_owed_save(session);
}

/// As [`save_on_level_start`], on a frame that has no time for the files: what
/// they get is read now, and [`step_owed_save`] sees to them on later frames.
pub(crate) fn owe_save_on_level_start(
    session: &mut Session,
    destination: Option<&str>,
    seam: Option<SeamLevelStart>,
) {
    session.saves.owed = collect_on_level_start(session, destination, seam);
}

/// Write the level start's save an earlier frame read, if one waits, wait for
/// one on its way to disk, and try again what a failing disk refused. Every save
/// file is then as the slots say.
pub(crate) fn write_owed_save(session: &mut Session) {
    let saves = &session.saves;
    if saves.owed.is_some() || saves.in_flight.is_some() || saves.has_unwritten_characters() {
        session.saves.write_owed();
        publish_save_rows(session);
    }
}

/// A frame's share of such a save, waiting for no disk: hand its files to a
/// thread, or take back what the thread did.
pub(crate) fn step_owed_save(session: &mut Session) {
    let saves = &mut session.saves;
    if saves.collect_finished() {
        publish_save_rows(session);
    } else if saves.in_flight.is_none()
        && let Some(writes) = saves.owed.take()
    {
        saves.write_aside(*writes);
        // With no thread to be had, the files are written already.
        if session.saves.in_flight.is_none() {
            publish_save_rows(session);
        }
    }
}

fn collect_on_level_start(
    session: &mut Session,
    destination: Option<&str>,
    seam: Option<SeamLevelStart>,
) -> Option<Box<SaveWrites>> {
    // One that still waits is the older.
    write_owed_save(session);
    // A level start arrives at its level-start spawns and forgets what the run
    // does not keep of the level; Continue's own arrival keeps both, and the
    // checkpoint's set, which Continue chose. A seam crossing arrives at the
    // seam's set, run or no run: the mark comes from the crossing, never from the
    // map.
    let continuing = session.saves.take_continue_arrival(destination);
    if let Some(seam) = seam.as_ref() {
        session.saves.set_seam_spawn_checkpoint(seam.name.clone());
    } else if !continuing {
        session.saves.set_spawn_checkpoint(None);
    }
    if let Some(catalog_id) = destination.filter(|_| !continuing) {
        let data = session.scripting.script_ctx.data_registry.borrow();
        session.saves.live_run.start_level(catalog_id, seam, &data);
    }
    if !session.state_store_lifecycle.can_save() {
        return None;
    }
    let progress = collect_progress(session)?;
    Some(Box::new(
        session.saves.writes(progress, SavePoint::LevelStart),
    ))
}

impl SaveSlots {
    /// Whether [`step_owed_save`] has anything to do now.
    pub(crate) fn owes_step(&self) -> bool {
        match self.in_flight {
            Some(_) => self.has_finished_in_flight(),
            None => self.owed.is_some(),
        }
    }

    /// A level start's save has not reached the disk, or no frame has heard.
    #[cfg(test)]
    pub(crate) fn has_a_save_to_finish(&self) -> bool {
        self.owed.is_some() || self.in_flight.is_some()
    }

    /// Before any other write, and before the selection it is for changes: a
    /// later save must not be written over by an earlier one.
    pub(super) fn write_owed(&mut self) {
        self.finish_in_flight();
        if let Some(writes) = self.owed.take() {
            self.write(*writes);
        }
        self.retry_unwritten_characters();
    }

    /// Write `progress` for `point`. A write that fails warns.
    pub(crate) fn save_progress(&mut self, progress: ProgressToSave, point: SavePoint) {
        self.write_owed();
        let writes = self.writes(progress, point);
        self.write(writes);
    }

    /// The files `point` writes: the run in play and its character together, or
    /// where quitting reverts neither; and the world always.
    fn writes(&self, progress: ProgressToSave, point: SavePoint) -> SaveWrites {
        let reverts = matches!(point, SavePoint::Quit) && self.quitting_reverts();
        let ProgressToSave {
            character,
            world,
            run,
        } = progress;
        let run = match self.run_active && !reverts {
            true => match self.run_write(run) {
                Some(write) => RunWrite::To(Box::new(write)),
                None => RunWrite::Nowhere,
            },
            false => RunWrite::None,
        };
        let character = character.filter(|_| !reverts);
        let has_character = character.is_some();
        let character = character.and_then(|record| self.character_write(record, &run));
        let world = self.world_write(world);
        SaveWrites {
            run,
            left_out: world.is_none() || has_character != character.is_some(),
            character,
            world,
            point,
        }
    }
}

/// A seam crossing's level start: the crossing seam's name and seat 0's
/// landmark-relative pose when it crossed inside the seam.
pub(crate) struct SeamLevelStart {
    pub(crate) name: String,
    pub(crate) pose: Option<postretro_sim::scripting::save_files::SeamPoseRecord>,
}

/// The frontend is entered by any path on the host or in single player: a
/// played level that just unloaded saves as its player quits, and any run in play
/// ends.
pub(crate) fn save_on_frontend_entry(session: &mut Session, played_level_unloaded: bool) {
    write_owed_save(session);
    if played_level_unloaded {
        let _ = save_progress(session, SavePoint::Quit);
    }
    end_run_at_frontend(session);
}

/// The run and its character go back to their files together, and the world
/// stays as it is.
pub(crate) fn return_run_to_its_file(session: &mut Session) {
    let with_run = session.saves.run_active();
    reload_store(session, with_run);
    set_seat_zero_from_selection(session);
}

/// The frontend is entered by any path, a failed run load or a resume
/// included: the run in play ends and its queued-load latch and arrival
/// clear. With a selected character seat 0 keeps what it carries: the gear a
/// played level's unload just harvested, which its save wrote, or the file's
/// where quitting reverted to it or the run could not be saved. If the
/// character's write alone failed, the next verb, save or reload tries it again,
/// and every one reads the character as that save had it. With no character
/// selected (or no saves at all) seat 0 carries nothing, so a level's pickups
/// never reach the next level.
pub(crate) fn end_run_at_frontend(session: &mut Session) {
    write_owed_save(session);
    if session.saves.run_unsaved {
        return_run_to_its_file(session);
    }
    session.saves.set_run_active(false);
    if !session.saves.run_active() {
        session.saves.live_run = Default::default();
    }
    session.saves.set_run_load_queued(false);
    session.saves.set_spawn_checkpoint(None);
    session.saves.clear_continue_arrival();
    session.saves.set_continue_seam_pose(None);
    if session.saves.selected_character().is_none() {
        set_seat_zero_from_selection(session);
    }
    publish_save_rows(session);
}
