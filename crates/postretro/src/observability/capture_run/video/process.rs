// Running another program without trusting it to end or to stay quiet.
// See: context/lib/rendering_pipeline.md §7.8

use std::io::{self, Read};
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

/// How often a program that is due to end is asked whether it has.
const POLL: Duration = Duration::from_millis(5);
/// How long a program's output may stay open after the program ended, which it
/// does while a program that one started still runs.
const CLOSING_TIME: Duration = Duration::from_secs(2);

/// How much of what a program says an error quotes.
pub(super) const LONGEST_REASON: usize = 4096;

/// A program that is stopped when this is dropped. A program that it started
/// itself is not: a launcher leaves behind the one it launched.
pub(super) struct Process(pub(super) Child);

impl Process {
    /// How it ended, or `None` if it still runs after `limit`.
    pub(super) fn exit_within(&mut self, limit: Duration) -> io::Result<Option<ExitStatus>> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = self.0.try_wait()? {
                return Ok(Some(status));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(POLL);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Both do nothing to a program that has been waited for.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Does `wait`, and calls `notice` once if that takes longer than `limit`.
pub(super) fn noticing_a_wait<T>(
    limit: Duration,
    notice: impl FnOnce() + Send,
    wait: impl FnOnce() -> T,
) -> T {
    let (done, waited) = channel::<()>();
    thread::scope(|scope| {
        scope.spawn(move || {
            if waited.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
                notice();
            }
        });
        // Dropped however `wait` ends, or the scope would wait out the limit.
        let _done = done;
        wait()
    })
}

/// The last of what a program writes to one of its outputs, read on a thread of
/// its own so that the program never waits for a reader.
///
/// Dropped unread, it waits for the output to close, for [`CLOSING_TIME`] at
/// most. By then whatever a stopped launcher left running has ended too, and let
/// go of its files, which Windows would not delete before. So drop the
/// [`Process`] and whatever holds its input first: while either is there, the
/// output may stay open for the whole of that time.
pub(super) struct Said(Option<Receiver<String>>);

impl Said {
    /// Keeps the last `limit` bytes of `output`, and never twice as many.
    pub(super) fn through(mut output: impl Read + Send + 'static, limit: usize) -> Self {
        let (closed, said) = channel();
        thread::spawn(move || {
            let mut kept = Vec::new();
            let mut chunk = [0; 4096];
            // A read that fails ends the output as its close does.
            while let Ok(read @ 1..) = output.read(&mut chunk) {
                kept.extend_from_slice(&chunk[..read]);
                if kept.len() >= 2 * limit {
                    kept.drain(..kept.len() - limit);
                }
            }
            let last = &kept[kept.len().saturating_sub(limit)..];
            let _ = closed.send(String::from_utf8_lossy(last).trim().to_string());
        });
        Self(Some(said))
    }

    /// Once the program has ended. Empty if it said nothing, and the second time.
    pub(super) fn text(&mut self) -> String {
        self.0
            .take()
            .and_then(|said| said.recv_timeout(CLOSING_TIME).ok())
            .unwrap_or_default()
    }

    /// [`Self::text`] as the end of an error.
    pub(super) fn reason(&mut self) -> String {
        let mut reason = self.text();
        if reason.is_empty() {
            reason.push_str("it gave no reason");
        }
        reason
    }
}

impl Drop for Said {
    fn drop(&mut self) {
        let _ = self.text();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn said_keeps_the_end_of_an_output_however_long() {
        let flood = "warning\n".repeat(100_000) + "the reason\n";
        let mut said = Said::through(io::Cursor::new(flood), 20);
        assert_eq!(said.text(), "warning\nthe reason");
        assert_eq!(Said::through(io::empty(), 20).text(), "");
    }

    #[test]
    fn only_a_wait_past_its_limit_is_noticed() {
        let (tell, told) = channel();
        // The wait ends only once it has been noticed.
        let noticed = noticing_a_wait(
            Duration::ZERO,
            move || tell.send(()).expect("the wait goes on"),
            || told.recv(),
        );
        assert_eq!(noticed, Ok(()));
        let limit = Duration::from_secs(3600);
        let notice = || panic!("a wait that is over is noticed");
        assert_eq!(noticing_a_wait(limit, notice, || 7), 7);
    }
}
