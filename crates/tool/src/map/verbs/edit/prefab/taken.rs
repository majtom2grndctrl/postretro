//! The warning on a script that asks for a group by a name a prefab verb
//! takes from it: scripts look groups up by name.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::BTreeMap;
use std::path::Path;

use postretro_level_compiler::name_scope::authored_group_name;

use crate::map::index::Index;
use crate::map::query::refs::{script_line, script_matches, scripts_for};

/// One warning a line of a script of the map at `file` that holds one of
/// `was`, the `_tb_name`s the run replaces, for groups now called `now`.
pub(super) fn warnings(
    index: &Index<'_>,
    file: &Path,
    was: &[&str],
    now: &str,
) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = was
        .iter()
        .filter_map(|name| authored_group_name(name))
        .collect();
    names.sort_unstable();
    names.dedup();
    names.retain(|name| name != now);
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let mut scripts = BTreeMap::new();
    scripts_for(file, index, &mut scripts)?;
    let mut warnings = Vec::new();
    for name in &names {
        for row in &script_matches(&scripts, name) {
            warnings.push(format!(
                "warning: script {} names `{name}`, which this run takes from a group; scripts \
                 find it as `{now}`",
                script_line(row)
            ));
        }
    }
    Ok(warnings)
}
