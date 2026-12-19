//! Test-only: holds a creation job past its last cancel check, built and
//! not yet replied, until the test releases it: a handshake, never a clock.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool, Bounded SH pool)

use std::sync::mpsc;

pub(crate) struct CreationHold {
    reached: mpsc::Sender<()>,
    release: mpsc::Receiver<()>,
}

impl CreationHold {
    /// The hold; a receiver told once the job reaches it; and the sender
    /// that releases it.
    pub(crate) fn new() -> (Self, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (reached, reached_rx) = mpsc::channel();
        let (release_tx, release) = mpsc::channel();
        (Self { reached, release }, reached_rx, release_tx)
    }

    /// On the upload thread: report the hold reached, then wait for the
    /// release, or for its sender to drop.
    pub(crate) fn wait(self) {
        let _ = self.reached.send(());
        let _ = self.release.recv();
    }
}
