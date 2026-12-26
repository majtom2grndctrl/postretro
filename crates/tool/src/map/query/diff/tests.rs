//! `diff`: how objects pair across two maps, and what the reports say of each pair.
//!
//! See: context/lib/testing_guide.md

mod entity_pins;
pub(crate) mod fixtures;
mod group_pins;
mod link_pins;
mod pins;
mod texture_pins;

use std::path::Path;

use super::report::{Entry, Report, Sizes};
use super::textures::TextureSizes;
use crate::map::document::Document;
use crate::map::index::Index;

/// One line per entry: `~ old -> new: reports`, `- old`, `+ new`.
pub(super) fn summarize(old: &Index<'_>, new: &Index<'_>, entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match (entry.old, entry.new) {
            (Some(from), Some(to)) => {
                let reports: Vec<String> = entry
                    .reports
                    .iter()
                    .map(|report| match report {
                        Report::Keys(keys) => format!(
                            "keys[{}]",
                            keys.iter()
                                .map(|key| key.key.as_str())
                                .collect::<Vec<_>>()
                                .join(",")
                        ),
                        Report::Moved { .. } => "moved".to_string(),
                        Report::Reshaped { .. } => "reshaped".to_string(),
                        Report::FacesRetextured(_) => "retextured".to_string(),
                        Report::Owner { from, to } => format!("owner[{from}->{to}]"),
                        Report::Container { from, to } => format!("container[{from}->{to}]"),
                        Report::Renamed { from, to } => format!("renamed[{from}->{to}]"),
                        Report::Link {
                            from,
                            to,
                            followed,
                            follows,
                        } => {
                            let id = |link: &Option<String>| link.clone().unwrap_or_default();
                            format!("link[{}:{followed}->{}:{follows}]", id(from), id(to))
                        }
                        Report::Readdressed => "readdressed".to_string(),
                        Report::Source(from) => format!("source[{from}]"),
                    })
                    .collect();
                format!(
                    "~ {} -> {}: {}",
                    old.descriptor(from),
                    new.descriptor(to),
                    reports.join(", ")
                )
            }
            (Some(from), None) => format!("- {}", old.descriptor(from)),
            (None, Some(to)) => format!("+ {}", new.descriptor(to)),
            (None, None) => String::new(),
        })
        .collect()
}

/// Diff two map texts, sizing textures as missing on both sides.
pub(super) fn diff(old: &str, new: &str) -> Vec<String> {
    let missing = TextureSizes::in_folder(Path::new("/nonexistent/textures"));
    diff_sized(old, new, &missing, &missing)
}

pub(super) fn diff_sized(
    old: &str,
    new: &str,
    old_sizes: &TextureSizes,
    new_sizes: &TextureSizes,
) -> Vec<String> {
    let (a, b) = (parse(old), parse(new));
    let (a, b) = (Index::build(&a), Index::build(&b));
    let sizes = Sizes {
        old: old_sizes,
        new: new_sizes,
    };
    let entries = super::diff(&a, &b, &sizes);
    summarize(&a, &b, &entries)
}

fn parse(text: &str) -> Document {
    Document::parse(text.to_string()).expect("a fixture parses")
}
