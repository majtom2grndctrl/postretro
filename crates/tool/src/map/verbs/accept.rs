//! `accept`: settle a map whose last write a save or a revert undid on
//! purpose, by dropping the record that makes every run warn of it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::path::Path;

use super::args::Args;
use super::edit::Seams;
use super::input::{Loaded, loaded};
use super::json::{Fields, Json};
use super::refusal::{Refusal, usage};
use super::{printed, walk};
use crate::map::lost_write::{self, LostObject, Standing};
use crate::map::output::Output;

/// What became of one file's record.
struct Row {
    file: String,
    /// `accepted`, `nothing_lost`, `no_record`, or `failed` where the record
    /// could not be dropped.
    outcome: &'static str,
    message: String,
    lost: Vec<LostObject>,
}

pub(super) fn accept(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    if args.positionals.is_empty() {
        return Err(usage("accept needs a map or a directory"));
    }
    // Every file is read before any record goes, so a mistyped path settles
    // nothing.
    let mut read = Vec::new();
    for file in walk::maps_named(&args.positionals)? {
        let input = loaded(&file, false)?;
        read.extend(input.maps);
    }
    let root = seams.cache.as_deref();
    let rows: Vec<Row> = read.iter().map(|map| Row::settle(map, root)).collect();
    let code = i32::from(rows.iter().any(|row| row.outcome == "failed"));
    let out = if args.json {
        let files = rows.iter().map(Row::json).collect();
        let fields = Fields::new().with("files", Json::Array(files));
        fields.build().to_json()
    } else {
        rows.iter()
            .map(|row| format!("{}: {}\n", row.file, row.message))
            .collect()
    };
    Ok(printed(code, out, String::new()))
}

impl Row {
    /// Settle `map`, whose record lies under `root`; `None` where the user
    /// has no cache, and so no record.
    fn settle(map: &Loaded, root: Option<&Path>) -> Self {
        let path = Path::new(&map.file);
        let standing = root.map(|root| {
            let text = map.document.print();
            (root, lost_write::standing(root, path, &map.document, &text))
        });
        let row = |outcome, message: String, lost| Self {
            file: map.file.clone(),
            outcome,
            message,
            lost,
        };
        match standing {
            None | Some((_, Standing::Unrecorded)) => {
                let message = "no write by postretro map is on record here, so there is nothing \
                               to accept";
                row("no_record", message.to_string(), Vec::new())
            }
            Some((_, Standing::Kept)) => {
                let message = "nothing is lost: the last write by postretro map still stands. Its \
                               record stays, so a later loss still warns.";
                row("nothing_lost", message.to_string(), Vec::new())
            }
            Some((root, Standing::Lost(loss))) => {
                let (outcome, after) = match lost_write::forget(root, path) {
                    Ok(()) => (
                        "accepted",
                        "Accepted; no later run warns of this write.".to_string(),
                    ),
                    Err(error) => (
                        "failed",
                        format!(
                            "Not accepted, and each run still warns: its record could not be \
                             removed ({error})."
                        ),
                    ),
                };
                let message = format!("{}\n{after}", loss.changes());
                row(outcome, message, loss.objects)
            }
        }
    }

    fn json(&self) -> Json {
        let lost = self.lost.iter().map(|object| {
            Fields::new()
                .with("change", object.change.word())
                .with("descriptor", Json::descriptor(&object.descriptor))
                .with("owner", object.owner_classname.clone())
                .build()
        });
        Fields::new()
            .with("file", self.file.as_str())
            .with("outcome", self.outcome)
            .with("lost", Json::Array(lost.collect()))
            .with("message", self.message.as_str())
            .build()
    }
}
