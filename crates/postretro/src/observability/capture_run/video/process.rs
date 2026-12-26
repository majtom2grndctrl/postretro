// Running another program without trusting it to end or to stay quiet.
// See: context/lib/rendering_pipeline.md §7.8

use std::io::{self, Read};
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

/// How often a program that is due to end is asked whether it has.
const POLL: Duration = Duration::from_millis(5);
/// How long a program's output may stay open after the program ended, which it
/// does while a program that one started still runs.
const CLOSING_TIME: Duration = Duration::from_secs(2);

/// A program that is stopped when this is dropped.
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

/// The last of what a program writes to one of its outputs, read on a thread of
/// its own so that the program never waits for a reader.
pub(super) struct Said(Receiver<String>);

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
        Self(said)
    }

    /// Once the program has ended. Empty if it said nothing.
    pub(super) fn text(&self) -> String {
        self.0.recv_timeout(CLOSING_TIME).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn said_keeps_the_end_of_an_output_however_long() {
        let flood = "warning\n".repeat(100_000) + "the reason\n";
        let said = Said::through(io::Cursor::new(flood), 20);
        assert_eq!(said.text(), "warning\nthe reason");
        assert_eq!(Said::through(io::empty(), 20).text(), "");
    }
}
