//! What a merge did or would do, as text for people and JSON for agents.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::map::output::json_string;

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Report {
    pub(crate) brushes_before: usize,
    pub(crate) brushes_after: usize,
    /// Brushes merged away, by the classname of the entity they were in.
    pub(crate) merged: BTreeMap<String, usize>,
    pub(crate) linked: LinkedReport,
    /// Brushes this run could have merged whose faces do not bound a closed
    /// convex solid.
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
    /// Brushes of groups never merged, linked or not: instances of a link
    /// differ, links nest, or the file does not resolve a group's parents.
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
            "{file}: {} -> {} ({} {merged})",
            brushes(self.brushes_before),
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
                    "  linked groups: {} of {} under {} link {ids} {merged}, every instance alike",
                    linked.mergeable,
                    brushes(linked.brushes),
                    linked.link_ids
                )
            } else {
                writeln!(
                    out,
                    "  linked groups: skipped {} under {} link {ids}; --linked-groups would merge away {}",
                    brushes(linked.brushes),
                    linked.link_ids,
                    linked.mergeable
                )
            };
        }
        if linked.irregular_brushes > 0 {
            let _ = writeln!(
                out,
                "  {} left alone: in linked groups whose copies differ or nest, or in groups \
                 the file does not resolve (duplicate group id, parent loop); `unlink` a copy that \
                 differs, or an inner group that nests, to free the rest",
                brushes(linked.irregular_brushes)
            );
        }
        if self.not_solid > 0 {
            let solids = if self.not_solid == 1 {
                "not a closed convex solid"
            } else {
                "not closed convex solids"
            };
            let _ = writeln!(out, "  {} left alone: {solids}", brushes(self.not_solid));
        }
        out
    }

    /// One object, keys in a fixed order. `written` is whether the file was
    /// replaced; `warnings` are the run's warnings without the stderr
    /// prefix, as the edit verbs' `warnings` holds them.
    pub(crate) fn json(&self, file: &str, written: bool, warnings: &[String]) -> String {
        let merged: Vec<String> = self
            .merged
            .iter()
            .map(|(class, count)| format!("{}:{count}", json_string(class)))
            .collect();
        let warnings: Vec<String> = warnings.iter().map(|text| json_string(text)).collect();
        let linked = &self.linked;
        format!(
            "{{\"file\":{},\"written\":{written},\"brushes_before\":{},\"brushes_after\":{},\
             \"merged\":{{{}}},\"linked_groups\":{{\"requested\":{},\"link_ids\":{},\"brushes\":{},\
             \"mergeable\":{},\"irregular_brushes\":{}}},\"not_solid\":{},\"warnings\":[{}]}}\n",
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
            warnings.join(","),
        )
    }
}

fn brushes(count: usize) -> String {
    if count == 1 {
        "1 brush".to_string()
    } else {
        format!("{count} brushes")
    }
}
