//! `diff` and `changes`: pair the objects of two versions of a map by their
//! data, never by printed descriptors, and report what changed. Descriptors
//! only report.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod content;
mod links;
pub(crate) mod lock;
pub(crate) mod pair;
pub(crate) mod report;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod textures;

use report::{Entry, Report, Sizes};

use super::kind_name;
use crate::map::index::Index;
use crate::map::verbs::json::{Fields, Json};

/// Everything that differs from `old` to `new`.
pub(crate) fn diff(old: &Index<'_>, new: &Index<'_>, sizes: &Sizes<'_>) -> Vec<Entry> {
    let pairs = pair::pair(old, new);
    report::diff(old, new, &pairs, sizes, false)
}

fn reports_json(new: &Index<'_>, reports: &[Report], fields: &mut Fields) {
    let from_to = |from: Json, to: Json| Fields::new().with("from", from).with("to", to).build();
    for report in reports {
        match report {
            Report::Keys(changes) => {
                let keys: Vec<Json> = changes
                    .iter()
                    .map(|change| {
                        Fields::new()
                            .with("key", change.key.as_str())
                            .with("old", change.old.clone())
                            .with("new", change.new.clone())
                            .build()
                    })
                    .collect();
                fields.push("keys", Json::Array(keys));
            }
            Report::Moved { from, to } => {
                fields.push(
                    "moved",
                    from_to(Json::descriptor(from), Json::descriptor(to)),
                );
            }
            Report::Reshaped { from, to } => {
                fields.push("reshaped", from_to(Json::bounds(from), Json::bounds(to)));
            }
            Report::FacesRetextured(faces) => {
                let faces: Vec<Json> = faces
                    .iter()
                    .map(|&face| Json::descriptor(new.descriptor(face)))
                    .collect();
                fields.push("faces_retextured", Json::Array(faces));
            }
            Report::Owner { from, to } => {
                fields.push(
                    "owner",
                    from_to(Json::descriptor(from), Json::descriptor(to)),
                );
            }
            Report::Container { from, to } => {
                fields.push(
                    "container",
                    from_to(Json::descriptor(from), Json::descriptor(to)),
                );
            }
            Report::Renamed { from, to } => {
                fields.push(
                    "renamed",
                    from_to(Json::Str(from.clone()), Json::Str(to.clone())),
                );
            }
            Report::Link {
                from,
                to,
                followed,
                follows,
            } => {
                let change = Fields::new()
                    .with("from", from.clone())
                    .with("to", to.clone())
                    .with("followed", *followed)
                    .with("follows", *follows);
                fields.push("link", change.build());
            }
            Report::Readdressed => fields.push("readdressed", true),
            Report::Source(from) => fields.push("source", Json::descriptor(from)),
        }
    }
}

/// One entry as `diff` and `changes` print it.
pub(crate) fn entry_json(old: &Index<'_>, new: &Index<'_>, entry: &Entry) -> Json {
    let kind = entry.old.or(entry.new).map_or("", kind_name);
    let mut fields = Fields::new().with("kind", kind);
    fields.push(
        "old",
        entry
            .old
            .map(|object| Json::descriptor(old.descriptor(object))),
    );
    fields.push(
        "new",
        entry
            .new
            .map(|object| Json::descriptor(new.descriptor(object))),
    );
    reports_json(new, &entry.reports, &mut fields);
    fields.build()
}

/// `changed`, `removed` and `added`, each in file order.
pub(crate) fn entries_json(old: &Index<'_>, new: &Index<'_>, entries: &[Entry]) -> Fields {
    let pick = |filter: fn(&Entry) -> bool| -> Json {
        Json::Array(
            entries
                .iter()
                .filter(|entry| filter(entry))
                .map(|entry| entry_json(old, new, entry))
                .collect(),
        )
    };
    Fields::new()
        .with(
            "changed",
            pick(|entry| entry.old.is_some() && entry.new.is_some()),
        )
        .with("removed", pick(|entry| entry.new.is_none()))
        .with("added", pick(|entry| entry.old.is_none()))
}
