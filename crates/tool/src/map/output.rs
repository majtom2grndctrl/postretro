//! What a `map` verb prints and how it exits, for people and for agents.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;

/// Why a verb did not finish.
#[derive(Debug, PartialEq)]
pub(crate) enum Failure {
    /// The command line is wrong. Exit status 2.
    Usage(String),
    /// The file is missing, unreadable, or cannot be read as an editable
    /// map. Exit status 2.
    Input(String),
    /// The edit was not made, and the message says why. Exit status 1.
    Refused(String),
}

/// Everything one run prints, and its exit status. A verb builds this and
/// prints nothing itself, so tests read exactly what a caller would.
#[derive(Debug, PartialEq)]
pub(crate) struct Output {
    pub(crate) code: i32,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Output {
    pub(crate) fn help() -> Self {
        Self {
            code: 0,
            stdout: format!("{}\n", super::HELP),
            stderr: String::new(),
        }
    }

    /// A failed run. The message for people goes to stderr under one
    /// prefix, with the file as the caller typed it. With `json`, stdout
    /// carries the same failure as one object, so a caller that asked for
    /// JSON parses stdout whatever the exit status.
    pub(crate) fn failure(file: Option<&str>, failure: &Failure, json: bool) -> Self {
        let (code, kind, message) = match failure {
            Failure::Usage(message) => (2, "input", message),
            Failure::Input(message) => (2, "input", message),
            Failure::Refused(message) => (1, "refused", message),
        };
        let mut stderr = String::from("postretro-tool map: ");
        if let Some(file) = file {
            let _ = write!(stderr, "{file}: ");
        }
        let _ = writeln!(stderr, "{message}");
        if matches!(failure, Failure::Usage(_)) {
            stderr.push_str("Run `postretro-tool map --help` for usage.\n");
        }
        let stdout = if json {
            format!(
                "{{\"file\":{},\"error\":{{\"kind\":\"{kind}\",\"message\":{}}}}}\n",
                file.map_or("null".to_string(), json_string),
                json_string(message),
            )
        } else {
            String::new()
        };
        Self {
            code,
            stdout,
            stderr,
        }
    }
}

pub(crate) fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
