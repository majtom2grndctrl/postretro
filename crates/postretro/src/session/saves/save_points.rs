// Save points: level starts and frontend entry write the run, the character and the world.
// See: context/lib/scripting.md §5 (Durable State Store)

use super::writer::SaveWrites;
use super::{RunCheckpoint, SaveSlots, collect_world_and_run, publish_save_rows};
use crate::session::Session;
use crate::session::progress_save::{ProgressToSave, collect_progress, save_world_and_character};
use postretro_sim::scripting::save_files::LedgerDocument;

/// What a level start saves, as it was when the level before unloaded.
#[derive(Debug)]
pub(super) struct LevelStartSave {
    /// The run in play, at the level it goes on in.
    run: Option<RunSave>,
    progress: ProgressToSave,
}

#[derive(Debug)]
struct RunSave {
    catalog_id: String,
    checkpoint: RunCheckpoint,
    live: LedgerDocument,
}

/// A level start on the host or in single player, after the level-change
/// harvest and before the next level installs. An active run writes first,
/// naming the destination, so a crash between the writes resumes the
/// destination with the earlier gear rather than the earlier level with the
/// later gear; then the character, then the world. A destination with no
/// catalog id (a path load) leaves the run's level unchanged.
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

/// Write the level start's save an earlier frame read, if one waits, and wait for
/// one on its way to disk. Every save file is then as the slots say.
pub(crate) fn write_owed_save(session: &mut Session) {
    if session.saves.owed.is_some() || session.saves.in_flight.is_some() {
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
        && let Some(writes) = saves.take_owed()
    {
        saves.write_aside(writes);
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
) -> Option<Box<LevelStartSave>> {
    // A level start arrives at its level-start spawns; Continue's own arrival
    // keeps the run's checkpoint set, which Continue chose. A seam crossing
    // arrives at the seam's set, run or no run: the mark comes from the
    // crossing, never from the map.
    if let Some(seam) = seam.as_ref() {
        session.saves.set_seam_spawn_checkpoint(seam.name.clone());
    } else if !session.saves.is_continue_arrival(destination) {
        session.saves.set_spawn_checkpoint(None);
    }
    // One that still waits is the older.
    write_owed_save(session);
    if !session.state_store_lifecycle.can_save() {
        return None;
    }
    let run = destination.filter(|_| session.saves.run_active());
    let run = run.map(|catalog_id| RunSave {
        catalog_id: catalog_id.to_owned(),
        checkpoint: match seam {
            Some(SeamLevelStart { name, pose }) => RunCheckpoint::Seam { name, pose },
            None => RunCheckpoint::LevelStart,
        },
        live: collect_world_and_run(session).1,
    });
    let progress = collect_progress(session)?;
    Some(Box::new(LevelStartSave { run, progress }))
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
        if let Some(writes) = self.take_owed() {
            self.write(writes);
        }
    }

    /// The files of the level start's save that waits. `None` with none, or with
    /// no slot for its run.
    fn take_owed(&mut self) -> Option<SaveWrites> {
        let LevelStartSave { run, progress } = *self.owed.take()?;
        let run = match run {
            None => None,
            Some(run) => {
                let write = self.run_progress_write(&run.catalog_id, run.checkpoint, run.live);
                if write.is_none() {
                    warn_run_did_not_save();
                    return None;
                }
                write
            }
        };
        Some(SaveWrites {
            run,
            ..self.progress_writes(progress)
        })
    }

    /// Write `progress`'s character and world files. A write that fails warns.
    pub(crate) fn save_progress(&mut self, progress: ProgressToSave) {
        self.write_owed();
        let writes = self.progress_writes(progress);
        self.write(writes);
    }

    fn progress_writes(&self, progress: ProgressToSave) -> SaveWrites {
        let ProgressToSave {
            character, world, ..
        } = progress;
        let has_character = character.is_some();
        let character = character.and_then(|record| self.character_write(record));
        let world = self.world_write(world);
        SaveWrites {
            run: None,
            left_out: world.is_none() || has_character != character.is_some(),
            character,
            world,
        }
    }
}

/// Writing the character then would pair the run's earlier level with this
/// level's gear.
pub(super) fn warn_run_did_not_save() {
    log::warn!("[State] the run did not save at this level start; keeping the character as it was");
}

/// A seam crossing's level start: the crossing seam's name and seat 0's
/// landmark-relative pose when it crossed inside the seam.
pub(crate) struct SeamLevelStart {
    pub(crate) name: String,
    pub(crate) pose: Option<postretro_sim::scripting::save_files::SeamPoseRecord>,
}

/// The frontend is entered by any path on the host or in single player: the
/// character and the world save when a played level just unloaded, and any
/// run in play ends.
pub(crate) fn save_on_frontend_entry(session: &mut Session, played_level_unloaded: bool) {
    write_owed_save(session);
    if played_level_unloaded {
        let _ = save_world_and_character(session);
    }
    end_run_at_frontend(session);
}

/// The frontend is entered by any path, a failed run load or a resume
/// included: the run in play ends and its queued-load latch and arrival
/// clear. With a selected character seat 0 keeps what it carries: the gear a
/// played level's unload just harvested, which its save wrote. If that write
/// failed, a level start or the exit writes it later; a verb that reloads the
/// character takes the file's instead. With no character selected (or no
/// saves at all) seat 0 carries nothing, so a level's pickups never reach the
/// next level.
pub(crate) fn end_run_at_frontend(session: &mut Session) {
    session.saves.set_run_active(false);
    session.saves.set_run_load_queued(false);
    session.saves.set_spawn_checkpoint(None);
    session.saves.clear_continue_arrival();
    session.saves.set_continue_seam_pose(None);
    if session.saves.selected_character().is_none() {
        super::set_seat_zero_from_selection(session);
    }
    publish_save_rows(session);
}
