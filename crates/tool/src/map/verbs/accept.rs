//! `accept`: settle a map whose last write a save or a revert undid on
//! purpose, by dropping the record that makes every run warn of it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::path::Path;

use super::args::Args;
use super::edit::Seams;
use super::input::loaded;
use super::json::{Fields, Json};
use super::refusal::{Refusal, usage};
use super::{printed, walk};
use crate::map::lost_write::{self, LostObject, Standing};
use crate::map::output::Output;

/// What became of one file's record.
struct Row {
    file: String,
    /// `accepted`, `nothing_lost`, `no_record`, or `failed` where a loss was
    /// found and the record stays.
    outcome: &'static str,
    message: String,
    lost: Vec<LostObject>,
}

/// How often a map that changes meanwhile is judged before its record stays.
const TRIES: usize = 2;

pub(super) fn accept(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    accept_while(args, seams, &mut |_| {})
}

/// [`accept`], with `meanwhile` called for each file between judging its loss
/// and dropping its record. Another run may write the map there.
pub(super) fn accept_while(
    args: &Args,
    seams: &Seams<'_>,
    meanwhile: &mut dyn FnMut(&str),
) -> Result<Output, Refusal> {
    if args.positionals.is_empty() {
        return Err(usage("accept needs a map or a directory"));
    }
    let files = walk::maps_named(&args.positionals)?;
    // Every file is read before any record goes, so a mistyped path settles
    // nothing.
    for file in &files {
        loaded(file, false)?;
    }
    let root = seams.cache.as_deref();
    let rows = files.iter().map(|file| Row::settle(file, root, meanwhile));
    let rows: Vec<Row> = rows.collect();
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

/// The text of `file` as it is now, and how its last write stands in it.
fn judge(file: &str, root: &Path) -> Result<(String, Standing), Refusal> {
    let read = loaded(file, false)?.maps;
    let document = &read.first().expect("a file is one map").document;
    let text = document.print();
    let standing = lost_write::standing(root, Path::new(file), document, &text);
    Ok((text, standing))
}

impl Row {
    fn new(file: &str, outcome: &'static str, message: impl Into<String>) -> Self {
        Self {
            file: file.to_string(),
            outcome,
            message: message.into(),
            lost: Vec::new(),
        }
    }

    /// Settle `file`, whose record lies under `root`; `None` where the user
    /// has no cache, and so no record. A record goes only if the file and the
    /// record still stand as judged: another run may have written both since,
    /// and its record is of an edit that is not lost.
    fn settle(file: &str, root: Option<&Path>, meanwhile: &mut dyn FnMut(&str)) -> Self {
        let none = "no write by postretro map is on record here, so there is nothing to accept";
        let Some(root) = root else {
            return Self::new(file, "no_record", none);
        };
        for _ in 0..TRIES {
            let Ok(judged) = judge(file, root) else {
                break;
            };
            let loss = match &judged.1 {
                Standing::Unrecorded => return Self::new(file, "no_record", none),
                Standing::Kept => {
                    let message = "nothing is lost: the last write by postretro map still stands. \
                                   Its record stays, so a later loss still warns.";
                    return Self::new(file, "nothing_lost", message);
                }
                Standing::Lost(loss) => loss,
            };
            meanwhile(file);
            if judge(file, root).ok().as_ref() != Some(&judged) {
                continue;
            }
            let (outcome, after) = match lost_write::forget(root, Path::new(file)) {
                Ok(()) => (
                    "accepted",
                    "Accepted; no later run warns of this write.".to_string(),
                ),
                Err(error) => (
                    "failed",
                    format!(
                        "Not accepted, and each run still warns: its record could not be removed \
                         ({error})."
                    ),
                ),
            };
            let message = format!("{}\n{after}", loss.changes());
            let lost = loss.objects.clone();
            return Self {
                lost,
                ..Self::new(file, outcome, message)
            };
        }
        Self::new(
            file,
            "failed",
            "not accepted: the map changed while accept read it, so its record stays. Run accept \
             again.",
        )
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
