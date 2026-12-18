//! The dev-tools split lines' writer: a drain formats its `[SH placement
//! split]` or `[SH eviction split]` line and hands it here, and one logging
//! thread writes it. A log write is a synchronous file write that on the Mac
//! perf target takes about 0.1 ms and, about once in 500 writes, stalls
//! 5–18 ms; on the frame thread it held the SH drain in `other`
//! (`streaming-frame-bounds--sh-pool` Task 8a's replay). Off it, the drain
//! keeps only the line's formatting and the send, metered as `diagnostics`.
//! See: context/lib/rendering_pipeline.md §12 (CPU Stage Timing)

use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};

/// One line for the logging thread: its log target and its text.
type Line = (&'static str, String);

static WRITER: OnceLock<Option<Sender<Line>>> = OnceLock::new();

/// Log `line` at info under `target`, from the logging thread. A process
/// that could not start the thread logs it here instead.
pub(super) fn info(target: &'static str, line: String) {
    let writer = WRITER.get_or_init(|| {
        let (sender, receiver) = channel::<Line>();
        std::thread::Builder::new()
            .name("sh-split-log".into())
            .spawn(move || {
                for (target, line) in receiver {
                    log::info!(target: target, "{line}");
                }
            })
            .ok()
            .map(|_| sender)
    });
    let unsent = match writer {
        Some(sender) => sender.send((target, line)).err().map(|error| error.0),
        None => Some((target, line)),
    };
    if let Some((target, line)) = unsent {
        log::info!(target: target, "{line}");
    }
}
