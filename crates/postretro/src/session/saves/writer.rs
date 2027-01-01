// A level start's save files: put together on the frame thread, then written
// there or on a thread of their own.
// See: context/lib/scripting.md §5 (Durable State Store)

use std::path::PathBuf;
use std::thread::JoinHandle;

use postretro_sim::scripting::save_files::{
    LedgerDocument, SaveFileError, SlotFile, write_document_bytes,
};

use super::SaveSlots;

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
    /// The run in play. If it fails, nothing after it is written.
    pub(super) run: Option<SlotWrite>,
    pub(super) character: Option<SlotWrite>,
    pub(super) world: Option<SlotWrite>,
    /// Something to save had no slot it could go to.
    pub(super) left_out: bool,
}

/// The files' paths and contents, which need nothing else of the frame thread.
struct SaveFiles {
    files: Vec<Result<(PathBuf, Vec<u8>), SaveFileError>>,
    /// The first file's failure keeps the others from being written.
    run_first: bool,
}

/// What came of each file tried, in order.
pub(super) type Written = Vec<Result<(), SaveFileError>>;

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
        let mut written = Written::new();
        for file in self.files {
            let result = file.and_then(|(path, bytes)| write_document_bytes(&path, &bytes));
            let stop = result.is_err() && self.run_first && written.is_empty();
            written.push(result);
            if stop {
                break;
            }
        }
        written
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
    fn files(&self) -> SaveFiles {
        let writes = [&self.run, &self.character, &self.world];
        let files = writes.into_iter().flatten().map(|write| {
            let bytes = write.document.to_vec()?;
            Ok((write.path.clone(), bytes))
        });
        SaveFiles {
            files: files.collect(),
            run_first: self.run.is_some(),
        }
    }
}

impl SaveInFlight {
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
            Some(Err(_)) => vec![Err(std::io::Error::other("the save thread panicked").into())],
            None => Written::new(),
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
        } = writes;
        let mut written = written.into_iter();
        if let Some(run) = run
            && !self.keep_one(run, written.next())
        {
            super::save_points::warn_run_did_not_save();
            return;
        }
        let mut saved = !left_out;
        for write in [character, world].into_iter().flatten() {
            saved &= self.keep_one(write, written.next());
        }
        // These two lines are named by the join-save tests.
        if saved {
            log::info!("[State] saved persistent slots to the world and character saves");
        } else {
            log::warn!("[State] failed to save persistent slots; the previous saves are kept");
        }
    }

    /// Whether `write` reached the disk.
    pub(super) fn keep_one(
        &mut self,
        write: SlotWrite,
        written: Option<Result<(), SaveFileError>>,
    ) -> bool {
        match written {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                log::warn!("[State] failed to save {}: {error}", write.path.display());
                return false;
            }
            None => return false,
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
