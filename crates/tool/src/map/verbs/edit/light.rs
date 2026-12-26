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
use crate::map::document::{Document, Entity, NodeId};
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

/// Each light the compiler refuses, with its error and the line of a recipe
/// that gave it that one.
#[derive(Default)]
pub(super) struct Broken(HashMap<NodeId, (String, usize)>);

impl Broken {
    /// Line `line` made `after` of `before`.
    pub(super) fn follow(&mut self, before: &Document, after: &Document, line: usize) {
        let before = before.entities_by_id();
        for entity in &after.entities {
            let untouched = || {
                let old = before.get(entity.id);
                old.is_some_and(|old| entity.shares_body(old))
            };
            if !is_light_classname(entity.classname()) || untouched() {
                continue;
            }
            match refusal(entity) {
                None => drop(self.0.remove(&entity.id)),
                Some(error) => {
                    let held = self.0.entry(entity.id).or_default();
                    if held.0 != error {
                        *held = (error, line);
                    }
                }
            }
        }
    }
}

/// Check each light `after` holds whose keys differ from `before`, naming
/// each through `describe`, after its line in `broken`; returns the problems
/// that refuse the run.
pub(super) fn check(
    before: &Document,
    after: &Document,
    broken: &Broken,
    describe: impl Fn(&Entity) -> String,
    notes: &mut Notes,
) -> Vec<String> {
    let mut problems = Vec::new();
    let before_by_id = before.entities_by_id();
    for entity in &after.entities {
        if !is_light_classname(entity.classname()) {
            continue;
        }
        let old = before_by_id.get(entity.id);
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
            let line = broken.0.get(&entity.id);
            let line = line.map(|(_, line)| format!("line {line}: "));
            problems.push(format!(
                "{}{}: {error}",
                line.unwrap_or_default(),
                describe(entity)
            ));
        }
    }
    problems
}
