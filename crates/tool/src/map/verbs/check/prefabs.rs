//! `check`'s rules on prefabs: instances that are not what their prefab holds
//! now, and what keeps a prefab file from being placed.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use super::finding::{Findings, Rule};
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::prefab::{self, Library, Reason};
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
    // Every verb looks for a prefab by its file's name.
    let name = prefab::prefab_of_file(Path::new(file)).filter(|name| !prefab::is_allowed(name));
    if let Some(name) = name {
        let is_free = |near: &String| {
            let there = Path::new(file).with_file_name(format!("{near}.prefab.map"));
            prefab::is_allowed(near) && !there.exists()
        };
        let near = Some(prefab::plain(&name)).filter(is_free);
        let near = near.map(|near| format!(", such as `{near}.prefab.map`"));
        let message = format!(
            "no map can hold an instance of this prefab: {}. Rename the file to one{}",
            Reason::BadName { name },
            near.unwrap_or_default()
        );
        findings.push(Rule::UnusablePrefab, Vec::new(), 1, message, None);
    }
    for refused in prefab::refused(index, file) {
        let message = format!(
            "no map can hold an instance of this prefab: {}",
            refused.message
        );
        findings.push(Rule::UnusablePrefab, refused.objects, 1, message, None);
    }
}
