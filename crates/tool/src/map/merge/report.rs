//! What a merge did or would do, as text for people and JSON for agents.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Report {
    pub(crate) brushes_before: usize,
    pub(crate) brushes_after: usize,
    /// Brushes merged away, by the classname of the entity they were in.
    pub(crate) merged: BTreeMap<String, usize>,
    pub(crate) linked: LinkedReport,
    /// Brushes in scope whose faces do not bound a closed convex solid.
    pub(crate) not_solid: usize,
}

/// TrenchBroom linked groups, which merge only on request and only whole.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct LinkedReport {
    /// Whether this run was asked to merge inside linked groups.
    pub(crate) requested: bool,
    /// Link ids whose instances are exact copies of each other.
    pub(crate) link_ids: usize,
    /// Brushes under those ids, every instance counted.
    pub(crate) brushes: usize,
    /// Of those, the brushes merging removes, every instance counted.
    pub(crate) mergeable: usize,
    /// Brushes never merged: their instances differ, or their links nest.
    pub(crate) irregular_brushes: usize,
}

impl Report {
    pub(crate) fn merged_away(&self) -> usize {
        self.brushes_before - self.brushes_after
    }

    pub(crate) fn text(&self, file: &str, would: bool) -> String {
        let mut out = String::new();
        let merged = if would {
            "would merge away"
        } else {
            "merged away"
        };
        let _ = writeln!(
            out,
            "{file}: {} brushes -> {} ({} {merged})",
            self.brushes_before,
            self.brushes_after,
            self.merged_away()
        );
        for (class, count) in &self.merged {
            let _ = writeln!(out, "  {class}: {count}");
        }
        let linked = &self.linked;
        if linked.brushes > 0 {
            let ids = if linked.link_ids == 1 { "id" } else { "ids" };
            let _ = if linked.requested {
                writeln!(
                    out,
                    "  linked groups: {} of {} brushes under {} link {ids} {merged}, every instance alike",
                    linked.mergeable, linked.brushes, linked.link_ids
                )
            } else {
                writeln!(
                    out,
                    "  linked groups: skipped {} brushes under {} link {ids}; --linked-groups would merge away {}",
                    linked.brushes, linked.link_ids, linked.mergeable
                )
            };
        }
        if linked.irregular_brushes > 0 {
            let _ = writeln!(
                out,
                "  linked groups: {} brushes left alone (instances differ, or links nest)",
                linked.irregular_brushes
            );
        }
        if self.not_solid > 0 {
            let _ = writeln!(
                out,
                "  {} brushes left alone: not closed convex solids",
                self.not_solid
            );
        }
        out
    }

    /// One object, keys in a fixed order.
    pub(crate) fn json(&self, file: &str, written: bool) -> String {
        let merged: Vec<String> = self
            .merged
            .iter()
            .map(|(class, count)| format!("{}:{count}", json_string(class)))
            .collect();
        let linked = &self.linked;
        format!(
            "{{\"file\":{},\"written\":{written},\"brushes_before\":{},\"brushes_after\":{},\
             \"merged\":{{{}}},\"linked_groups\":{{\"merged\":{},\"link_ids\":{},\"brushes\":{},\
             \"mergeable\":{},\"irregular_brushes\":{}}},\"not_solid\":{}}}\n",
            json_string(file),
            self.brushes_before,
            self.brushes_after,
            merged.join(","),
            linked.requested,
            linked.link_ids,
            linked.brushes,
            linked.mergeable,
            linked.irregular_brushes,
            self.not_solid,
        )
    }
}

fn json_string(value: &str) -> String {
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
