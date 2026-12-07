//! Reading the launched engine's telemetry file while it runs: its
//! `run_start` gives the run id the reducer selects by and says whether
//! playback can run in this engine, and its captured log names the
//! first-launch accessibility panel if it shows.
//!
//! See: context/lib/development_guide.md §6.5

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The engine's log line when the first-launch hold begins
/// (`startup/first_launch_hold.rs`). A tool test pins it to the engine source.
pub(super) const PANEL_LOG_LINE: &str =
    "first launch: showing the accessibility panel before any level loads";

/// What the file has said so far.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) run_id: Option<String>,
    /// Why playback cannot run in this engine, from `run_start`'s producers.
    pub(super) playback_refused: Option<String>,
    pub(super) panel_shown: bool,
}

/// Follows a telemetry file by byte offset, keeping a cut last line until
/// its newline arrives.
pub(super) struct TelemetryTail {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    pub(super) seen: Seen,
}

impl TelemetryTail {
    pub(super) fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            offset: 0,
            partial: Vec::new(),
            seen: Seen::default(),
        }
    }

    /// Read what the engine appended since the last poll. A file not made
    /// yet reads as nothing new.
    pub(super) fn poll(&mut self) {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return;
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        let Ok(read) = file.read_to_end(&mut bytes) else {
            return;
        };
        self.offset += read as u64;
        self.partial.extend_from_slice(&bytes);
        while let Some(end) = self.partial.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            observe_line(&mut self.seen, &String::from_utf8_lossy(&line));
        }
    }
}

/// Fold one telemetry line into what has been seen. Only the engine's own
/// lines count, and only its first run.
pub(super) fn observe_line(seen: &mut Seen, line: &str) {
    let Ok(envelope) = serde_json::from_str::<Value>(line.trim()) else {
        return;
    };
    if envelope["source"] != "engine" {
        return;
    }
    let run = envelope["run"].as_str();
    match envelope["kind"].as_str() {
        Some("run_start") if seen.run_id.is_none() => {
            seen.run_id = run.map(str::to_string);
            seen.playback_refused = playback_refusal(&envelope["payload"]);
        }
        Some("log")
            if run.is_some()
                && run == seen.run_id.as_deref()
                && envelope["payload"]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains(PANEL_LOG_LINE)) =>
        {
            seen.panel_shown = true;
        }
        _ => {}
    }
}

/// `None` when `run_start` lists the playback producer enabled.
fn playback_refusal(payload: &Value) -> Option<String> {
    let entry = payload["producers"]
        .as_array()
        .and_then(|producers| producers.iter().find(|p| p["producer"] == "playback"));
    let Some(entry) = entry else {
        return Some("the engine's run_start lists no playback producer".to_string());
    };
    match entry["state"].as_str() {
        Some("enabled") => None,
        state => Some(match entry["reason"].as_str() {
            Some(reason) => format!("playback is {}: {reason}", state.unwrap_or("unknown")),
            None => format!("playback is {}", state.unwrap_or("unknown")),
        }),
    }
}
