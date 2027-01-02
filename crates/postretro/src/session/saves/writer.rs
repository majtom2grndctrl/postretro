// A save point's files: put together on the frame thread, then written there or
// on a thread of their own.
// See: context/lib/scripting.md §5 (Durable State Store)

use std::path::PathBuf;
use std::thread::JoinHandle;

use postretro_sim::scripting::save_files::{
    LedgerDocument, SaveFileError, SlotFile, write_document, write_document_bytes,
};

use super::{SavePoint, SaveSlots};

/// Which slot a document goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlotKey {
    Character(usize),
    Run(usize),
    World,
}

/// One slot's next document, and the file it is written to.
#[derive(Debug)]
pub(super) struct SlotWrite {
    pub(super) slot: SlotKey,
    pub(super) path: PathBuf,
    pub(super) document: LedgerDocument,
}

/// A save point's files, in the order they are written.
#[derive(Debug)]
pub(super) struct SaveWrites {
    pub(super) run: RunWrite,
    pub(super) character: Option<SlotWrite>,
    pub(super) world: Option<SlotWrite>,
    /// Something to save had no slot it could go to.
    pub(super) left_out: bool,
    pub(super) point: SavePoint,
}

/// The run's file. The character's is written only once the run's file has all
/// that happened in the run: its gear would else stand beside what the run has
/// it still to take or pay for. Within one save that is the order of the files,
/// and [`SaveSlots::character_write`] sees to it between saves.
#[derive(Debug)]
pub(super) enum RunWrite {
    /// No run is in play.
    None,
    To(Box<SlotWrite>),
    /// The run has no slot it could go to.
    Nowhere,
}

/// The files' paths and contents, which need nothing else of the frame thread.
struct SaveFiles {
    run: Option<SaveFile>,
    character: Option<SaveFile>,
    world: Option<SaveFile>,
}

type SaveFile = Result<(PathBuf, Vec<u8>), SaveFileError>;

/// What came of each file tried.
#[derive(Debug, Default)]
pub(super) struct Written {
    run: Option<Result<(), SaveFileError>>,
    character: Option<Result<(), SaveFileError>>,
    world: Option<Result<(), SaveFileError>>,
}

/// [`SaveWrites`] on their way to disk. Dropped, it waits for them.
#[derive(Debug)]
pub(super) struct SaveInFlight {
    /// `None` once taken by [`Self::finish`].
    writes: Option<SaveWrites>,
    thread: Option<JoinHandle<Written>>,
}

/// Holds a test's writer thread back until it hears from this, or its sender goes.
#[cfg(test)]
pub(crate) type WriterGate = std::sync::mpsc::Receiver<()>;

impl SaveFiles {
    fn write(self) -> Written {
        let write =
            |file: SaveFile| file.and_then(|(path, bytes)| write_document_bytes(&path, &bytes));
        let run = self.run.map(write);
        let character = self.character.filter(|_| !matches!(run, Some(Err(_))));
        Written {
            character: character.map(write),
            world: self.world.map(write),
            run,
        }
    }

    /// [`Self::write`], on a thread of its own.
    fn write_aside(
        self,
        #[cfg(test)] gate: Option<WriterGate>,
    ) -> std::io::Result<JoinHandle<Written>> {
        let thread = std::thread::Builder::new().name("save-writer".to_owned());
        thread.spawn(move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            self.write()
        })
    }
}

impl SaveWrites {
    /// The run as it is to be saved.
    pub(super) fn run_mut(&mut self) -> Option<&mut LedgerDocument> {
        match &mut self.run {
            RunWrite::To(write) => Some(&mut write.document),
            RunWrite::None | RunWrite::Nowhere => None,
        }
    }

    fn files(&self) -> SaveFiles {
        let file = |write: &SlotWrite| {
            let bytes = write.document.to_vec()?;
            Ok((write.path.clone(), bytes))
        };
        let (run, runless) = match &self.run {
            RunWrite::None => (None, false),
            RunWrite::To(write) => (Some(file(write.as_ref())), false),
            RunWrite::Nowhere => (None, true),
        };
        let character = self.character.as_ref().filter(|_| !runless);
        SaveFiles {
            run,
            character: character.map(file),
            world: self.world.as_ref().map(file),
        }
    }
}

impl SaveInFlight {
    /// What the slots hold once the files are written. The thread has its own.
    pub(super) fn writes_mut(&mut self) -> Option<&mut SaveWrites> {
        self.writes.as_mut()
    }

    fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Wait for the files.
    fn finish(mut self) -> Option<(SaveWrites, Written)> {
        let written = self.join();
        Some((self.writes.take()?, written))
    }

    fn join(&mut self) -> Written {
        let joined = self.thread.take().map(JoinHandle::join);
        match joined {
            Some(Ok(written)) => written,
            Some(Err(_)) => {
                log::warn!("[State] the save thread panicked");
                Written::default()
            }
            None => Written::default(),
        }
    }
}

impl Drop for SaveInFlight {
    fn drop(&mut self) {
        self.join();
    }
}

impl SaveSlots {
    /// Write `writes` now.
    pub(super) fn write(&mut self, writes: SaveWrites) {
        let written = writes.files().write();
        self.keep_written(writes, written);
    }

    /// Write `writes` on a thread of their own. The slots keep their documents
    /// until [`Self::collect_finished`] or a wait finds the files written.
    pub(super) fn write_aside(&mut self, writes: SaveWrites) {
        debug_assert!(self.in_flight.is_none(), "one save at a time is on its way");
        match self.start_writer(writes.files()) {
            Ok(thread) => {
                self.in_flight = Some(SaveInFlight {
                    writes: Some(writes),
                    thread: Some(thread),
                });
            }
            Err(error) => {
                log::warn!("[State] no thread to write saves on: {error}");
                self.write(writes);
            }
        }
    }

    fn start_writer(&mut self, files: SaveFiles) -> std::io::Result<JoinHandle<Written>> {
        #[cfg(test)]
        if self.no_writer_thread {
            return Err(std::io::Error::other("refused by the test"));
        }
        files.write_aside(
            #[cfg(test)]
            self.writer_gate.take(),
        )
    }

    /// The save on its way to disk is there, or failed: keep what it wrote.
    /// Whether one was.
    pub(super) fn collect_finished(&mut self) -> bool {
        let finished = self.in_flight.take_if(|save| save.is_finished());
        let any = finished.is_some();
        if let Some(finished) = finished {
            self.keep_finished(finished);
        }
        any
    }

    /// Wait for the save on its way to disk, if one is.
    pub(super) fn finish_in_flight(&mut self) {
        if let Some(in_flight) = self.in_flight.take() {
            self.keep_finished(in_flight);
        }
    }

    /// The writer thread is done, if one ran.
    pub(super) fn has_finished_in_flight(&self) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(SaveInFlight::is_finished)
    }

    fn keep_finished(&mut self, in_flight: SaveInFlight) {
        if let Some((writes, written)) = in_flight.finish() {
            self.keep_written(writes, written);
        }
    }

    /// Bring the slots in step with what reached the disk, and say how it went. A
    /// failed write warns and keeps the slot's document.
    fn keep_written(&mut self, writes: SaveWrites, written: Written) {
        let SaveWrites {
            run,
            character,
            world,
            left_out,
            point,
        } = writes;
        let run_saved = match run {
            RunWrite::None => None,
            RunWrite::To(run) => Some(self.keep_one(*run, written.run)),
            RunWrite::Nowhere => Some(false),
        };
        if let Some(saved) = run_saved {
            self.run_unsaved = !saved;
        }
        let run_saved = run_saved != Some(false);
        let has_character = character.is_some();
        let world_saved = world.is_none_or(|world| self.keep_one(world, written.world));
        // A character goes to disk only beside its run, so one that was held back
        // did not fail.
        let character_failed = if run_saved {
            character.is_some_and(|character| !self.keep_one(character, written.character))
        } else {
            log::warn!("[State] the run did not save {point}; keeping the character as it was");
            false
        };
        // These two lines are named by the join-save tests.
        if character_failed || !world_saved || left_out {
            log::warn!("[State] failed to save persistent slots; the previous saves are kept");
        } else if run_saved {
            let saves = if has_character {
                "world and character saves"
            } else {
                "world save"
            };
            log::info!("[State] saved persistent slots to the {saves}");
        }
    }

    /// Try again to write each character that could not be. One that still
    /// cannot was warned of when it first failed.
    pub(super) fn retry_unwritten_characters(&mut self) {
        for write in std::mem::take(&mut self.unwritten_characters) {
            match write_document(&write.path, &write.document) {
                Ok(()) => {
                    log::info!("[State] saved {} at last", write.path.display());
                    self.keep_one(write, Some(Ok(())));
                }
                Err(_) => self.unwritten_characters.push(write),
            }
        }
    }

    pub(super) fn has_unwritten_characters(&self) -> bool {
        !self.unwritten_characters.is_empty()
    }

    /// `slot`'s file is newer than what could not be written to it, or gone.
    pub(super) fn forget_unwritten(&mut self, slot: SlotKey) {
        self.unwritten_characters.retain(|write| write.slot != slot);
    }

    /// Whether `write` reached the disk. A character's that did not waits to be
    /// tried again.
    pub(super) fn keep_one(
        &mut self,
        write: SlotWrite,
        written: Option<Result<(), SaveFileError>>,
    ) -> bool {
        self.forget_unwritten(write.slot);
        if !matches!(written, Some(Ok(()))) {
            if let Some(Err(error)) = written {
                log::warn!("[State] failed to save {}: {error}", write.path.display());
            }
            if matches!(write.slot, SlotKey::Character(_)) {
                self.unwritten_characters.push(write);
            }
            return false;
        }
        let slot = match write.slot {
            SlotKey::Character(index) => self.characters.get_mut(index),
            SlotKey::Run(index) => self.runs.get_mut(index),
            SlotKey::World => Some(self.world.get_or_insert(SlotFile::Empty)),
        };
        if let Some(slot) = slot {
            *slot = SlotFile::Occupied(Box::new(write.document));
        }
        true
    }
}
