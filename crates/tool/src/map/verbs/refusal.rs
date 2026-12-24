//! A run that did not finish: the refusal every verb returns, and how it
//! prints, with its candidates.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;
use std::num::NonZeroUsize;

use super::json::{Fields, Json};
use crate::map::index::descriptor::shell_word;
use crate::map::output::{Failure, Output};

/// A run that did not finish: why, and for an ambiguous selection, the
/// candidates.
pub(crate) struct Refusal {
    pub(super) file: Option<String>,
    pub(super) failure: Failure,
    /// `(file, descriptor)`.
    pub(super) candidates: Vec<(String, String)>,
    /// Whether candidates print their file.
    pub(super) with_files: bool,
    /// Counts by class, for a render refused over its mark ceiling.
    pub(super) counts: Vec<(String, usize)>,
    /// The line of a recipe that did not run.
    pub(super) line: Option<NonZeroUsize>,
    /// Whether that line was at work on the map the lines above it left.
    pub(super) midway: bool,
}

/// How a refusal over a verb's own problems opens.
pub(crate) const NOTHING_WRITTEN: &str = "refused; nothing written";

impl Refusal {
    pub(crate) fn failure(file: Option<String>, failure: Failure) -> Self {
        Self {
            file,
            failure,
            candidates: Vec::new(),
            with_files: false,
            counts: Vec::new(),
            line: None,
            midway: false,
        }
    }

    /// The same, as line `number` of a recipe's.
    pub(crate) fn on_line(mut self, number: usize) -> Self {
        let (Failure::Usage(message) | Failure::Input(message) | Failure::Refused(message)) =
            &mut self.failure;
        message.insert_str(0, &format!("line {number}: "));
        self.line = NonZeroUsize::new(number);
        self
    }

    /// The same, from line `number` at work on the map the lines above left.
    pub(crate) fn midway(self, number: usize) -> Self {
        Self {
            midway: true,
            ..self.on_line(number)
        }
    }

    pub(crate) fn with_counts(mut self, counts: Vec<(String, usize)>) -> Self {
        self.counts = counts;
        self
    }

    /// The refusal as one of a run's problems, its candidates after it;
    /// `None` for bad input or arguments, which fail the run alone with
    /// exit status 2.
    pub(crate) fn as_problem(&self) -> Option<String> {
        let Failure::Refused(message) = &self.failure else {
            return None;
        };
        let mut problem = message.clone();
        if !self.candidates.is_empty() {
            let names: Vec<String> = self
                .candidates
                .iter()
                .map(|(_, descriptor)| shell_word(descriptor).into_owned())
                .collect();
            let _ = write!(problem, ": {}", names.join(", "));
        }
        Some(problem)
    }

    pub(crate) fn output(self, json: bool) -> Output {
        let mut output = Output::failure(self.file.as_deref(), &self.failure, false);
        for (file, descriptor) in &self.candidates {
            let descriptor = shell_word(descriptor);
            if self.with_files {
                let _ = writeln!(output.stderr, "  {file}: {descriptor}");
            } else {
                let _ = writeln!(output.stderr, "  {descriptor}");
            }
        }
        if let (true, Some(line), Failure::Refused(message)) =
            (self.midway, self.line, &self.failure)
        {
            let opening = format!("line {line}: {NOTHING_WRITTEN}");
            let unwritten = if message.starts_with(&opening) {
                ""
            } else {
                "nothing written; "
            };
            let _ = writeln!(
                output.stderr,
                "  {unwritten}line {line} names objects as the lines before it left them"
            );
        }
        if json {
            let (kind, message) = match &self.failure {
                Failure::Usage(message) | Failure::Input(message) => ("input", message),
                Failure::Refused(message) => ("refused", message),
            };
            let mut error = Fields::new()
                .with("kind", kind)
                .with("message", message.as_str());
            if let Some(line) = self.line {
                error.push("line", line.get());
            }
            if !self.candidates.is_empty() {
                let candidates: Vec<Json> = self
                    .candidates
                    .iter()
                    .map(|(file, descriptor)| {
                        Fields::new()
                            .with("file", file.as_str())
                            .with("descriptor", Json::descriptor(descriptor))
                            .build()
                    })
                    .collect();
                error.push("candidates", Json::Array(candidates));
            }
            if !self.counts.is_empty() {
                let mut counts = Fields::new();
                for (class, count) in &self.counts {
                    counts.push(class, *count);
                }
                error.push("counts", counts);
            }
            output.stdout = Fields::new()
                .with("file", self.file.clone())
                .with("error", error)
                .build()
                .to_json();
        }
        output
    }
}

pub(super) fn usage(message: impl Into<String>) -> Refusal {
    Refusal::failure(None, Failure::Usage(message.into()))
}
