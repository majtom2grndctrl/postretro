//! The warning on a script that asks for a group by a name a prefab verb
//! takes from it: scripts look groups up by name.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use postretro_level_compiler::name_scope::authored_group_name;

use crate::map::index::Index;
use crate::map::query::refs::{ScriptLines, script_line, scripts_for};

/// One warning a line of a script of the map at `file` that holds one of
/// `was`, the `_tb_name`s the run replaces, for groups now called `now`.
pub(super) fn warnings(
    index: &Index<'_>,
    file: &Path,
    was: &[&str],
    now: &str,
) -> Result<Vec<String>, String> {
    let was = was.iter().filter_map(|name| authored_group_name(name));
    let taken = was.filter(|name| name != now);
    let taken = taken.map(|name| (name, Some(now.to_string())));
    told(index, file, &taken.collect())
}

/// [`warnings`], for names as scripts read them, each with the one its group
/// has now; `None` for a group that is gone.
pub(super) fn told(
    index: &Index<'_>,
    file: &Path,
    taken: &BTreeSet<(String, Option<String>)>,
) -> Result<Vec<String>, String> {
    if taken.is_empty() {
        return Ok(Vec::new());
    }
    let mut scripts = BTreeMap::new();
    scripts_for(file, index, &mut scripts)?;
    let scripts = ScriptLines::read(&scripts);
    let mut warnings = Vec::new();
    for (name, now) in taken {
        let now = match now {
            Some(now) => format!("; scripts find it as `{now}`"),
            None => ", which is gone".to_string(),
        };
        for row in &scripts.matches(name) {
            warnings.push(format!(
                "warning: script {} names `{name}`, which this run takes from a group{now}",
                script_line(row)
            ));
        }
    }
    Ok(warnings)
}
