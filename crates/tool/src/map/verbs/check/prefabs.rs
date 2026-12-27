//! `check`'s rules on prefabs: instances that are not what their prefab holds
//! now, and what keeps a prefab file from being placed.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use super::finding::{Findings, Rule};
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::prefab::{self, Library};
use crate::map::view::ObjectId;

/// Each link of instances that is not current, once. One in a prefab's file is
/// [`unusable`]'s to tell: no verb saves or rebuilds it there.
pub(super) fn instances(
    index: &Index<'_>,
    file: &Path,
    definitions: &Definitions,
    findings: &mut Findings,
) {
    if prefab::prefab_of_file(file).is_some() {
        return;
    }
    let library = Library::of_map(file);
    let shown = file.display().to_string();
    let here = prefab::Here {
        index,
        file: &shown,
        library: &library,
        definitions,
    };
    for link in prefab::instance_links(index, file, definitions) {
        if let Some(message) = link.says(&here, None) {
            let at_fault = link.at_fault().into_iter().map(ObjectId::Group);
            findings.push(Rule::Instance, at_fault.collect(), 1, message, None);
        }
    }
}

/// All that `place` refuses in the prefab file `file`.
pub(super) fn unusable(index: &Index<'_>, file: &str, findings: &mut Findings) {
    for refused in prefab::refused(index, file) {
        let message = format!(
            "no map can hold an instance of this prefab: {}",
            refused.message
        );
        findings.push(Rule::UnusablePrefab, refused.objects, 1, message, None);
    }
}
