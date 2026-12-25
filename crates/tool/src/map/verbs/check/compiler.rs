//! What `check` relays from the compiler: its refusal, the leaks it finds,
//! and its warnings in its own words, less those that say nothing new.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::HashMap;

use glam::DVec3;
use postretro_level_compiler::format::quake_map::entity_origin::canonical_entity_origin;
use postretro_level_compiler::map_format::DEFAULT_MAP_FORMAT;

use super::brushes::is_static;
use super::finding::{Fault, Findings, Rule};
use crate::map::document::Entity;
use crate::map::verbs::prl_build::{Outcome, Report, Run, Seed, SeedOutcome, Source};
use crate::map::view::{ObjectId, View};

/// Point classes whose place loses nothing past the walls: a sun and an
/// attack pool work from anywhere, and a waypoint is where a mover's origin
/// goes, as a door that slides away does.
const PLACELESS: [&str; 3] = ["light_sun", "ai_attack_pool", "kinematic_waypoint"];

/// Slack on an origin the compiler prints to a thousandth of a metre.
const PRINTED_EPSILON: f64 = 0.000_6;

/// Report `run` beside what the tool's own rules found. Whether it tested
/// anything for leaks.
pub(super) fn relay(view: &View<'_>, run: &Run, findings: &mut Findings) -> bool {
    let words = Words::of(view);
    let tested = match &run.outcome {
        Outcome::Rejected(message) => {
            findings.push(
                Rule::Rejected,
                words.objects(message),
                1,
                format!(
                    "the compiler rejects the map: {message}. It stops at its first error, before \
                     it tests for leaks, so run check again once this is mended"
                ),
                None,
            );
            false
        }
        Outcome::Report(report) => leaks(view, report, findings),
    };
    let said: Vec<Fault> = findings.faults().cloned().collect();
    for warning in &run.warnings {
        if is_default_notice(warning) || said.iter().any(|fault| repeats(warning, fault, view)) {
            continue;
        }
        let objects = words.objects(warning);
        findings.push(Rule::CompilerWarning, objects, 1, warning.clone(), None);
    }
    tested
}

/// The entities the outside reaches, or that nothing could be tested.
/// Whether any was.
fn leaks(view: &View<'_>, report: &Report, findings: &mut Findings) -> bool {
    let seeds: Vec<_> = report
        .seeds
        .iter()
        .filter_map(|seed| match seed.source {
            Source::Entity(entity) => Some((entity, seed)),
            Source::From(_) => None,
        })
        .filter(|(entity, _)| !PLACELESS.contains(&view.entity(*entity).classname()))
        .collect();
    for (entity, seed) in &seeds {
        let message = match seed.outcome {
            SeedOutcome::Leaks if !seed.see_through.is_empty() => {
                "the outside of the map reaches this entity through a see-through brush, such as \
                 glass or a grate, which closes nothing. `postretro map leaks` names it and prints \
                 the way in; put an opaque brush behind it"
            }
            SeedOutcome::Leaks if !seed.path.is_empty() => {
                "the outside of the map reaches this entity: a wall around it is open, or it \
                 stands behind the walls. `postretro map leaks` prints the way in; close it with \
                 a brush, or `move` the entity inside"
            }
            SeedOutcome::Leaks | SeedOutcome::Outside => {
                "this entity stands outside the map's walls; `move` it inside, or build walls \
                 around it"
            }
            SeedOutcome::Sealed | SeedOutcome::Solid => continue,
        };
        findings.add_fault(
            Rule::Leak,
            Some(ObjectId::Entity(*entity)),
            message,
            Fault::Unsealed,
        );
    }
    let is_tested = |seed: &Seed| seed.outcome != SeedOutcome::Solid;
    let (why, fault) = if report.probe_in_solid {
        let why = "the point the compiler takes for the map's outside lies in solid";
        (why, Some(Fault::ProbeInSolid))
    } else if seeds.is_empty() {
        let why = "the map holds no point entity that has to stand inside its walls; add a \
                   `player_spawn`";
        (why, None)
    } else if !seeds.iter().any(|(_, seed)| is_tested(seed)) {
        let why = "every point entity lies inside a brush; `move` one into the open";
        (why, None)
    } else {
        return true;
    };
    findings.push(
        Rule::LeaksUntested,
        Vec::new(),
        1,
        format!("nothing was tested for leaks: {why}"),
        fault,
    );
    false
}

/// A notice that an absent key takes its default: nothing is wrong.
fn is_default_notice(warning: &str) -> bool {
    warning
        .split_once(" missing '")
        .is_some_and(|(_, rest)| rest.contains("'; defaulting to "))
}

/// Whether `warning` is the compiler's word for `fault`, which a finding of
/// the tool's is over.
fn repeats(warning: &str, fault: &Fault, view: &View<'_>) -> bool {
    let owner = |entity: usize| {
        let class = view.document.entities[entity].classname();
        class == "worldspawn" && warning.starts_with("worldspawn ")
            || warning.contains(&format!("entity {entity} '{class}'"))
    };
    match fault {
        Fault::Value { entity, key, value } => {
            owner(*entity)
                && warning.contains(&format!("`{key}`"))
                && [format!("`{value}`"), format!("\"{value}\"")]
                    .iter()
                    .any(|value| warning.contains(value))
        }
        Fault::Key { entity, key } => owner(*entity) && warning.contains(&format!("`{key}`")),
        Fault::Reference { key, name } => warning.contains(&format!("{key} `{name}` matches no ")),
        Fault::SharedId(id) => warning.contains(&format!("duplicate func_group `_tb_id` `{id}`")),
        Fault::BadContainerId => warning.contains("func_group marker(s) have an empty `_tb_id`"),
        Fault::Unsealed => warning.starts_with("No interior empty leaves remain"),
        Fault::ProbeInSolid => warning.starts_with("Exterior probe landed in a solid leaf"),
        Fault::FogCap => warning.contains(" cap reached (") && warning.starts_with("fog_"),
    }
}

/// The map's objects by the ways a compiler message gives one.
struct Words<'v, 'd> {
    view: &'v View<'d>,
    by_source: HashMap<usize, ObjectId>,
    /// By class and `name`.
    by_name: HashMap<(&'d str, &'d str), Vec<ObjectId>>,
    /// The world's solid brushes as the compiler numbers them.
    solids: Vec<usize>,
}

impl<'v, 'd> Words<'v, 'd> {
    fn of(view: &'v View<'d>) -> Self {
        let mut by_source = HashMap::new();
        by_source.extend(view.worldspawn.map(|at| (at, ObjectId::Worldspawn)));
        let mut by_name: HashMap<_, Vec<ObjectId>> = HashMap::new();
        for (at, held) in view.entities.iter().enumerate() {
            by_source.insert(held.source, ObjectId::Entity(at));
            let entity: &'d Entity = view.entity(at);
            let name = entity.property("name").unwrap_or_default().trim();
            if !name.is_empty() {
                let held = by_name.entry((entity.classname(), name)).or_default();
                held.push(ObjectId::Entity(at));
            }
        }
        let groups = view.groups.iter().enumerate();
        by_source.extend(groups.map(|(at, group)| (group.source, ObjectId::Group(at))));
        let layers = view.layers.iter().enumerate();
        by_source
            .extend(layers.filter_map(|(at, layer)| Some((layer.source?, ObjectId::Layer(at)))));
        // Worldspawn's come first wherever the file has it.
        let (world, others): (Vec<usize>, Vec<usize>) = (0..view.brushes.len())
            .filter(|&brush| is_static(view, brush))
            .partition(|&brush| Some(view.brushes[brush].source.0) == view.worldspawn);
        Self {
            view,
            by_source,
            by_name,
            solids: [world, others].concat(),
        }
    }

    /// The objects `message` gives by entity number, else by origin, else by
    /// class and name, else by brush number, in the order it gives them.
    fn objects(&self, message: &str) -> Vec<ObjectId> {
        let mut found = self.numbered(message);
        if found.is_empty() {
            found = self.placed(message);
        }
        if found.is_empty() {
            found = self.named(message);
        }
        if found.is_empty() {
            found = self.brushes(message);
        }
        found
    }

    /// `entity 12 'light'`.
    fn numbered(&self, message: &str) -> Vec<ObjectId> {
        let mentions = message.match_indices("entity ").filter_map(|(at, word)| {
            let (number, rest) = message[at + word.len()..].split_once(" '")?;
            let (class, _) = rest.split_once('\'')?;
            let source: usize = number.parse().ok()?;
            let entity = self.view.document.entities.get(source)?;
            (entity.classname() == class).then(|| self.by_source.get(&source).copied())?
        });
        mentions.collect()
    }

    /// `light_spot @ (1.000, 2.000, 3.000)`, or `light at DVec3(1.0, 2.0,
    /// 3.0)`, in metres on the engine's axes.
    fn placed(&self, message: &str) -> Vec<ObjectId> {
        let mut found = Vec::new();
        for mark in [" @ (", " at DVec3("] {
            for (at, _) in message.match_indices(mark) {
                let class = message[..at].rsplit([' ', ':']).next().unwrap_or_default();
                let Some(point) = message[at + mark.len()..]
                    .split_once(')')
                    .and_then(|(point, _)| triple(point))
                else {
                    continue;
                };
                let entities = self.view.entities.iter().enumerate();
                found.extend(entities.filter_map(|(at, held)| {
                    let entity = self.view.entity(at);
                    let is_class = entity.classname() == class
                        || class == "light" && entity.classname().starts_with("light");
                    let origin = held.origin?;
                    // Some messages give the point the engine places it at.
                    let placed = canonical_entity_origin(entity.classname(), origin);
                    let near = [origin, placed]
                        .iter()
                        .any(|&at| (in_engine(at) - point).abs().max_element() <= PRINTED_EPSILON);
                    (is_class && near).then_some(ObjectId::Entity(at))
                }));
            }
        }
        found
    }

    /// ``switch `lift_call` ``.
    fn named(&self, message: &str) -> Vec<ObjectId> {
        let mut found = Vec::new();
        for (at, _) in message.match_indices(" `") {
            let class = message[..at].rsplit(' ').next().unwrap_or_default();
            let Some((name, _)) = message[at + 2..].split_once('`') else {
                continue;
            };
            if let Some(held) = self.by_name.get(&(class, name)) {
                found.extend(held);
            }
        }
        found
    }

    /// `brush 12 (tex 'wall')`: none unless that brush carries the texture.
    fn brushes(&self, message: &str) -> Vec<ObjectId> {
        let mentions = message.match_indices("brush ").filter_map(|(at, word)| {
            let (number, rest) = message[at + word.len()..].split_once(" (tex '")?;
            let (texture, _) = rest.split_once('\'')?;
            let brush = *self.solids.get(number.parse::<usize>().ok()?)?;
            let (entity, held) = self.view.brushes[brush].source;
            let faces = &self.view.document.entities[entity].brushes[held].faces;
            faces
                .iter()
                .any(|face| face.surface.texture.eq_ignore_ascii_case(texture))
                .then_some(ObjectId::Brush(brush))
        });
        mentions.collect()
    }
}

fn triple(text: &str) -> Option<DVec3> {
    let numbers: Vec<f64> = text
        .split(", ")
        .map(|number| number.parse().ok())
        .collect::<Option<_>>()?;
    Some(DVec3::from_array(numbers.try_into().ok()?))
}

/// A map point as the compiler places it: metres, y up.
fn in_engine(at: DVec3) -> DVec3 {
    DVec3::new(-at.y, at.z, -at.x) * DEFAULT_MAP_FORMAT.units_to_meters()
}
