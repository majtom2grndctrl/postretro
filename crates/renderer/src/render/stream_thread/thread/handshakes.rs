// How tests hold the stream thread, wait on it and end it: handshakes, never sleeps.
// See: context/lib/testing_guide.md

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;

use super::super::commands::Command;
use super::StreamThread;

impl StreamThread {
    /// Run `work` on the thread after everything sent before it.
    pub(crate) fn run_on_thread(&self, work: impl FnOnce() + Send + 'static) {
        let _ = self.commands.send(Command::Run {
            lane: None,
            work: Box::new(work),
        });
    }

    /// Return once every job sent so far is built and its slices are on
    /// their lane.
    pub(crate) fn wait_idle(&self) {
        let (send, receive) = mpsc::channel();
        self.run_on_thread(move || send.send(()).unwrap());
        receive.recv().expect("the stream thread answers");
    }

    /// Hold the thread until the sender is sent to or dropped.
    pub(crate) fn park(&self) -> mpsc::Sender<()> {
        let (send, receive) = mpsc::channel::<()>();
        self.run_on_thread(move || {
            let _ = receive.recv();
        });
        send
    }

    /// The thread's counted streaming work since the last read.
    pub(crate) fn take_work(&self) -> crate::render::uploads::work_counters::StreamWork {
        let (send, receive) = mpsc::channel();
        self.run_on_thread(move || {
            send.send(crate::render::uploads::work_counters::take())
                .unwrap();
        });
        receive.recv().expect("the stream thread answers")
    }

    /// Return once the thread, with nothing sent to it, is parked or about to
    /// park: only a wake makes it look at its channels again.
    pub(crate) fn wait_parked(&self) {
        let (send, receive) = mpsc::channel();
        let parks = Arc::clone(&self.parks);
        self.run_on_thread(move || send.send(parks.load(Ordering::Acquire)).unwrap());
        let before = receive.recv().expect("the stream thread answers");
        while self.parks.load(Ordering::Acquire) == before {
            std::thread::yield_now();
        }
    }

    /// End the thread after everything sent before it.
    pub(crate) fn exit(&self) {
        let _ = self.commands.send(Command::Exit);
    }
}

/// Fire `release` if `work` has not returned within a generous bound, and
/// report whether it had to: a drain that waits on a parked thread would
/// otherwise hang the test.
pub(crate) fn without_waiting<T>(release: mpsc::Sender<()>, work: impl FnOnce() -> T) -> (T, bool) {
    let (done, finished) = mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        let fired = finished
            .recv_timeout(std::time::Duration::from_secs(20))
            .is_err();
        let _ = release.send(());
        fired
    });
    let value = work();
    let _ = done.send(());
    (value, watchdog.join().unwrap())
}
