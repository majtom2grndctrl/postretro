//! The light check: each point, spot or sun light a run adds or changes
//! goes through the compiler's own translation, so the tool refuses what
//! the build would refuse. A light that failed before the run warns and is
//! written, so an agent can still repair an author's broken light. The
//! translator's warnings are the build's; the tool installs no logger, so
//! they never print here.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use glam::DVec3;
use postretro_level_compiler::format::quake_map::light::{is_light_classname, translate_light};

use super::Notes;
use crate::map::document::{Document, Entity};
use crate::map::edit::ops::parse_vector;

/// The compiler's error for `entity`, if it refuses it.
fn refusal(entity: &Entity) -> Option<String> {
    let classname = entity.classname();
    let props: HashMap<String, String> = entity.properties.iter().cloned().collect();
    let origin = entity
        .property("origin")
        .and_then(parse_vector)
        .unwrap_or(DVec3::ZERO);
    translate_light(&props, origin, classname)
        .err()
        .map(|error| format!("the compiler refuses this {classname}: {error}"))
}

/// Check each light `after` holds whose keys differ from `before`, naming
/// each through `describe`; returns the problems that refuse the run.
pub(super) fn check(
    before: &Document,
    after: &Document,
    describe: impl Fn(&Entity) -> String,
    notes: &mut Notes,
) -> Vec<String> {
    let mut problems = Vec::new();
    let before_by_id = before.entities_by_id();
    for entity in &after.entities {
        if !is_light_classname(entity.classname()) {
            continue;
        }
        let old = before_by_id.get(&entity.id).copied();
        if old.is_some_and(|old| old.properties == entity.properties) {
            continue;
        }
        let Some(error) = refusal(entity) else {
            continue;
        };
        let broken_before =
            old.is_some_and(|old| is_light_classname(old.classname()) && refusal(old).is_some());
        if broken_before {
            notes.warnings.push(format!(
                "warning: {}: {error}; it did before this edit too, so it is written",
                describe(entity)
            ));
        } else {
            problems.push(format!("{}: {error}", describe(entity)));
        }
    }
    problems
}
