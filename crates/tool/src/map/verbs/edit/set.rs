//! `set` and `unset`: entity keys, absolute or relative, checked against
//! the engine FGD.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::fmt::Write as _;

use super::linked::{Counterpart, Place};
use super::{Notes, Opening, Seams, Session, entity_node, open, path_and_rest};
use crate::map::document::{Document, Entity};
use crate::map::edit::Transaction;
use crate::map::edit::decimal::Decimal;
use crate::map::edit::facing;
use crate::map::fgd::{self, KeyType, ValueCheck};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::output::Output;
use crate::map::select;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};
use crate::map::view::ObjectId;

/// How an assignment changes a key, or `face set` a face field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Set,
    Scale,
    Add,
}

impl Op {
    fn sign(self) -> &'static str {
        match self {
            Op::Set => "=",
            Op::Scale => "*=",
            Op::Add => "+=",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Assignment {
    pub(super) key: String,
    pub(super) op: Op,
    pub(super) value: String,
}

impl Assignment {
    /// `key=value`, not a relative change.
    pub(super) fn is_absolute(&self) -> bool {
        self.op == Op::Set
    }

    pub(super) fn typed(&self) -> String {
        format!("{}{}{}", self.key, self.op.sign(), self.value)
    }
}

/// `key=value`, `key*=value` or `key+=value`, where `key` is a bare key
/// name. A selection term never reads that way: every term that holds `=`
/// starts with a prefix such as `key:`.
pub(super) fn assignment(word: &str) -> Option<Assignment> {
    let (left, value) = word.split_once('=')?;
    let (key, op) = if let Some(key) = left.strip_suffix('*') {
        (key, Op::Scale)
    } else if let Some(key) = left.strip_suffix('+') {
        (key, Op::Add)
    } else {
        (left, Op::Set)
    };
    let mut characters = key.chars();
    let first = characters.next()?;
    let key_like = (first.is_ascii_alphabetic() || first == '_')
        && characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    key_like.then(|| Assignment {
        key: key.to_string(),
        op,
        value: value.to_string(),
    })
}

/// Why the tool will not write `key` itself, if it will not.
pub(super) fn owned(key: &str) -> Option<&'static str> {
    match key {
        "classname" => Some("an entity's class is not a key the tool edits"),
        "origin" => Some("use `move` to change an origin"),
        "locked" => Some("`locked` is the author's alone; set it in TrenchBroom"),
        _ if key.starts_with("_tb_") => {
            Some("`_tb_*` keys are TrenchBroom's; group and layer edits are their own commands")
        }
        _ => None,
    }
}

/// Why the map format cannot hold `text` as a value, if it cannot. A value
/// ending in a backslash would print as `\"`, which TrenchBroom reads as an
/// escaped quote that never closes the value.
pub(super) fn unwritable(text: &str) -> Option<&'static str> {
    if text.contains(['"', '\n', '\r']) {
        Some("a key value cannot hold a double quote or a line break")
    } else if text.ends_with('\\') {
        Some("a key value cannot end in a backslash, which would escape its closing quote")
    } else {
        None
    }
}

/// `problem` with a "did you mean" clause naming `close`, if any.
pub(super) fn suggest(problem: &mut String, close: &[String]) {
    if let Some(suggestion) = fgd::did_you_mean(close) {
        let _ = write!(problem, "; {suggestion}?");
    }
}

fn owned_refusal(key: &str, reason: &str) -> Refusal {
    Refusal::failure(
        None,
        crate::map::output::Failure::Refused(format!("cannot change `{key}`: {reason}")),
    )
}

pub(in crate::map::verbs) fn set(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, rest) = path_and_rest(args, "set")?;
    let (assignments, terms): (Vec<_>, Vec<_>) =
        rest.iter().partition(|word| assignment(word).is_some());
    let assignments: Vec<Assignment> = assignments.iter().filter_map(|w| assignment(w)).collect();
    let terms: Vec<String> = terms.into_iter().cloned().collect();
    if assignments.is_empty() {
        return Err(usage("set needs at least one key=value"));
    }
    if terms.is_empty() {
        return Err(usage("set needs a selection"));
    }
    for assignment in &assignments {
        if let Some(reason) = owned(&assignment.key) {
            return Err(owned_refusal(&assignment.key, reason));
        }
        if let Some(reason) = unwritable(&assignment.value) {
            return Err(usage(format!("`{}`: {reason}", assignment.typed())));
        }
    }
    let opening = open(&path)?;
    let undeclared = args.switch("--undeclared");
    edit_entities(
        &opening,
        args,
        seams,
        &terms,
        &touched(&assignments),
        |run, entity, index, object, wanted, notes, problems| {
            let descriptor = shell_word(index.descriptor(object)).into_owned();
            let classname = entity.classname().to_string();
            let class = fgd::engine().class(&classname);
            if class.is_none() && classname != "worldspawn" {
                notes.warnings.push(format!(
                "warning: {descriptor}: class `{classname}` is not in the engine FGD; its keys are not checked"
            ));
            }
            let id = entity.id;
            for assignment in &assignments {
                let key = &assignment.key;
                if !wanted(key) {
                    continue;
                }
                let decl = class.and_then(|class| class.key(key));
                if let Some(class) = class
                    && decl.is_none()
                    && !undeclared
                {
                    let mut problem =
                        format!("{descriptor}: `{classname}` declares no key `{key}`");
                    suggest(&mut problem, &fgd::close_keys(class, key));
                    problem.push_str("; pass --undeclared to write it anyway");
                    problems.push(problem);
                    return;
                }
                let current = run
                    .entity(id)
                    .and_then(|entity| entity.property(key))
                    .map(str::to_string);
                let value = match assignment.op {
                    Op::Set => assignment.value.clone(),
                    op => {
                        let Some(current) = current else {
                            let mut problem =
                                format!("{descriptor} has no `{key}` for `{}`", assignment.typed());
                            if let Some(default) = decl.and_then(|decl| decl.default.as_deref()) {
                                let _ = write!(
                                    problem,
                                    "; the FGD default is {default}, and the tool never writes it for you"
                                );
                            }
                            problems.push(problem);
                            return;
                        };
                        let whole = decl.is_some_and(|decl| {
                            matches!(decl.ty, KeyType::Integer | KeyType::Color255)
                        });
                        match relative(&current, op, &assignment.value, whole) {
                            Ok((value, rounded)) => {
                                if let Some(exact) = rounded {
                                    notes.notes.push(format!(
                                    "{descriptor}: `{}` on {current} gives {exact}; `{key}` takes whole numbers, so wrote {value}",
                                    assignment.typed()
                                ));
                                }
                                value
                            }
                            Err(reason) => {
                                problems.push(format!(
                                    "{descriptor}: `{}` {reason}",
                                    assignment.typed()
                                ));
                                return;
                            }
                        }
                    }
                };
                if let Some(decl) = decl {
                    match fgd::check_value(decl, &value) {
                        ValueCheck::Fine => {}
                        ValueCheck::Warn(message) => {
                            notes
                                .warnings
                                .push(format!("warning: {descriptor}: {message}; written anyway"));
                        }
                        ValueCheck::Refuse(message) => {
                            problems.push(format!(
                                "{descriptor}: `{key}` cannot be {value:?}: {message}"
                            ));
                            return;
                        }
                    }
                }
                if let Err(reason) = run.set_key(id, key, &value) {
                    problems.push(format!("{descriptor}: {reason}"));
                    return;
                }
            }
        },
    )
}

pub(in crate::map::verbs) fn unset(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "unset")?;
    let Some(key) = terms.pop() else {
        return Err(usage("unset needs a selection and a key"));
    };
    if terms.is_empty() {
        return Err(usage("unset needs a selection and a key"));
    }
    if let Some(reason) = owned(&key) {
        return Err(owned_refusal(&key, reason));
    }
    let opening = open(&path)?;
    edit_entities(
        &opening,
        args,
        seams,
        &terms,
        std::slice::from_ref(&key),
        |run, entity, index, object, wanted, _, problems| {
            if !wanted(&key) {
                return;
            }
            let descriptor = shell_word(index.descriptor(object)).into_owned();
            match run.unset_key(entity.id, &key) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    let mut problem = format!("{descriptor} has no key `{key}`");
                    let close = select::suggest::close_matches(
                        &key,
                        entity.properties.iter().map(|(name, _)| name.as_str()),
                    );
                    suggest(&mut problem, &close);
                    problems.push(problem);
                }
                Err(reason) => problems.push(format!("{descriptor}: {reason}")),
            }
        },
    )
}

/// The keys an assignment list touches, each once, in order.
fn touched(assignments: &[Assignment]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for assignment in assignments {
        if !keys.contains(&assignment.key) {
            keys.push(assignment.key.clone());
        }
    }
    keys
}

/// What one selected entity is to its link: outside any; the source of
/// its correspondence; or another selected instance's copy of the source.
#[derive(Clone, Copy)]
enum Role {
    Plain,
    Source,
    Copy(usize),
}

/// The selected objects inside linked instances that are one child of
/// the link: the first in file order is the source.
struct Class {
    place: Place,
    source: usize,
    counterparts: Vec<Counterpart>,
    /// The union of `_tb_protected_properties` over every instance's copy,
    /// selected or not: TrenchBroom's sync reads it so, and leaves a key any
    /// copy protects to each copy.
    protected: Vec<String>,
}

/// Select entities once as read, apply `edit` to each in file order, and
/// finish. `edit` gets the working tree, the entity as read, the index as
/// read and its object, the run's notes, and the problems that refuse the
/// run; every problem across every object refuses the run together.
fn edit_entities(
    opening: &Opening,
    args: &Args,
    seams: &Seams<'_>,
    terms: &[String],
    keys: &[String],
    mut edit: impl FnMut(
        &mut Transaction<'_>,
        &Entity,
        &Index<'_>,
        ObjectId,
        &dyn Fn(&str) -> bool,
        &mut Notes,
        &mut Vec<String>,
    ),
) -> Result<Output, Refusal> {
    let mut session = Session::new(opening, args);
    let objects = session.select(terms, args.all)?;
    let document = &opening.input.maps[0].document;
    let mut classes: Vec<Class> = Vec::new();
    let mut plan = Vec::new();
    for &object in &objects {
        session.lock(object);
        let Some(id) = entity_node(&session.index, object) else {
            let problem = format!(
                "{} is not an entity; keys belong to entities",
                session.describe(object)
            );
            session.problems.push(problem);
            continue;
        };
        let source = document
            .entities
            .iter()
            .position(|entity| entity.id == id)
            .expect("a selected entity is in the document");
        let place = session
            .links
            .place(source)
            .filter(|place| place.position > 0);
        let role = match place {
            None => Role::Plain,
            Some(place) => {
                let same = |class: &Class| {
                    class.place.link == place.link && class.place.position == place.position
                };
                if let Some(found) = classes.iter().position(same) {
                    Role::Copy(found)
                } else {
                    let counterparts = match session.links.counterparts(document, place) {
                        Ok(counterparts) => counterparts,
                        Err(reason) => {
                            session.problems.push(reason);
                            continue;
                        }
                    };
                    let protected = protected_keys(
                        std::iter::once(source)
                            .chain(counterparts.iter().map(|copy| copy.entity))
                            .map(|entity| &document.entities[entity]),
                    );
                    classes.push(Class {
                        place,
                        source,
                        counterparts,
                        protected,
                    });
                    Role::Source
                }
            }
        };
        plan.push((object, source, role));
    }

    for &(object, source, role) in &plan {
        let entity = &document.entities[source];
        let Session {
            index,
            run,
            notes,
            problems,
            ..
        } = &mut session;
        let every = |_: &str| true;
        let protected_only = |key: &str| match role {
            Role::Copy(class) => classes[class].protected.iter().any(|held| held == key),
            _ => true,
        };
        let wanted: &dyn Fn(&str) -> bool = match role {
            Role::Copy(_) => &protected_only,
            _ => &every,
        };
        edit(run, entity, index, object, wanted, notes, problems);
    }

    for class in &classes {
        mirror(&mut session, document, class, keys, &objects);
    }
    session.finish(seams)
}

fn protected_keys<'d>(entities: impl Iterator<Item = &'d Entity>) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for entity in entities {
        for key in entity
            .property("_tb_protected_properties")
            .unwrap_or_default()
            .split(';')
            .filter(|key| !key.is_empty())
        {
            if !keys.iter().any(|held| held == key) {
                keys.push(key.to_string());
            }
        }
    }
    keys
}

/// Carry the source's result for each unprotected key into every other
/// instance's copy, as TrenchBroom's next sync from the source would, and
/// flag each copy whose earlier value differed from the source's. A copy
/// among the `selected` objects passed the lock test already.
fn mirror(
    session: &mut Session<'_>,
    document: &Document,
    class: &Class,
    keys: &[String],
    selected: &[ObjectId],
) {
    let unprotected: Vec<&String> = keys
        .iter()
        .filter(|key| !class.protected.contains(key))
        .collect();
    if unprotected.is_empty() {
        return;
    }
    let source = &document.entities[class.source];
    let Some(result) = session.run.entity(source.id).cloned() else {
        return;
    };
    let source_object = session
        .object_of(class.source)
        .expect("an entity or a group");
    let source_name = session.describe(source_object);
    let link = session.links.links[class.place.link].id.clone();
    for counterpart in &class.counterparts {
        let copy = &document.entities[counterpart.entity];
        let Some(object) = session.object_of(counterpart.entity) else {
            continue;
        };
        if !selected.contains(&object) {
            session.lock(object);
        }
        let name = session.describe(object);
        let linear = counterpart.motion.rotation;
        // A facing key turns into the copy's frame, as a re-clone would.
        let in_frame =
            |properties: &[(String, String)], key: &str| -> Result<Option<String>, String> {
                let value = properties
                    .iter()
                    .find(|(held, _)| held == key)
                    .map(|(_, value)| value.clone());
                if value.is_none() || !facing::is_facing_key(key) {
                    return Ok(value);
                }
                match facing::turned(result.classname(), properties, linear)? {
                    Some((turned, written)) if turned == key => Ok(Some(written)),
                    _ => Ok(value),
                }
            };
        for key in &unprotected {
            let (wanted, earlier) = match (
                in_frame(&result.properties, key),
                in_frame(&source.properties, key),
            ) {
                (Ok(wanted), Ok(earlier)) => (wanted, earlier),
                (Err(reason), _) | (_, Err(reason)) => {
                    session
                        .problems
                        .push(format!("{name}: in `link:{link}`: {reason}"));
                    continue;
                }
            };
            let current = session
                .run
                .entity(copy.id)
                .and_then(|entity| entity.property(key))
                .map(str::to_string);
            if current != wanted {
                let done = match &wanted {
                    Some(value) => session.run.set_key(copy.id, key, value).map(|_| ()),
                    None => session.run.unset_key(copy.id, key).map(|_| ()),
                };
                if let Err(reason) = done {
                    session.problems.push(format!("{name}: {reason}"));
                    continue;
                }
            }
            let held = copy.property(key);
            if held != earlier.as_deref() {
                let was = match held {
                    Some(value) => format!("held `{key}` {value}"),
                    None => format!("had no `{key}`"),
                };
                let had = match &earlier {
                    Some(value) => format!("{source_name} held {value}"),
                    None => format!("{source_name} had none"),
                };
                let now = match &wanted {
                    Some(value) => format!("it now holds {value}"),
                    None => "it now has none".to_string(),
                };
                session.notes.notes.push(format!(
                    "{name}: this linked copy {was} where {had}; {now}, as TrenchBroom's next \
                     sync from {source_name} would leave it"
                ));
            }
        }
    }
}

fn relative(
    current: &str,
    op: Op,
    operand: &str,
    whole: bool,
) -> Result<(String, Option<String>), String> {
    let numbers = |text: &str| -> Option<Vec<Decimal>> {
        let parsed: Option<Vec<Decimal>> = text.split_whitespace().map(Decimal::parse).collect();
        parsed.filter(|numbers| !numbers.is_empty())
    };
    let values = numbers(current)
        .ok_or_else(|| format!("needs a number or a list of numbers, not {current:?}"))?;
    let operands = numbers(operand)
        .ok_or_else(|| format!("takes a number or a list of numbers, not {operand:?}"))?;
    if operands.len() != 1 && operands.len() != values.len() {
        return Err(format!(
            "gives {} numbers for a value of {}; give one, or one per number",
            operands.len(),
            values.len()
        ));
    }
    let mut exact = Vec::with_capacity(values.len());
    for (position, value) in values.iter().enumerate() {
        let by = operands[if operands.len() == 1 { 0 } else { position }];
        let result = match op {
            Op::Scale => value.mul(by),
            Op::Add => value.add(by),
            Op::Set => Some(by),
        }
        .ok_or_else(|| "gives a number too long to write exactly".to_string())?;
        exact.push(result);
    }
    let join = |numbers: &[Decimal]| {
        numbers
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    };
    if whole && exact.iter().any(|number| !number.is_whole()) {
        let rounded: Vec<Decimal> = exact.iter().map(|number| number.round()).collect();
        return Ok((join(&rounded), Some(join(&exact))));
    }
    Ok((join(&exact), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assignments_read_apart_from_selection_terms() {
        assert_eq!(
            assignment("light*=1.5"),
            Some(Assignment {
                key: "light".into(),
                op: Op::Scale,
                value: "1.5".into()
            })
        );
        assert_eq!(
            assignment("_color=255 200 160").map(|a| a.op),
            Some(Op::Set)
        );
        assert_eq!(
            assignment("_falloff_range+=-100").map(|a| a.op),
            Some(Op::Add)
        );
        assert_eq!(assignment("key:light=300"), None);
        assert_eq!(assignment("light@0,0,64"), None);
        assert_eq!(assignment("=3"), None);
    }

    #[test]
    fn relative_ops_compute_in_decimal_and_round_whole_types() {
        let run = |current, op, operand, whole| relative(current, op, operand, whole).unwrap();
        assert_eq!(run("8", Op::Scale, "1.1", false), ("8.8".into(), None));
        assert_eq!(run("0.2", Op::Add, "0.1", false), ("0.3".into(), None));
        assert_eq!(run("2.50", Op::Scale, "2", false), ("5".into(), None));
        assert_eq!(
            run("303", Op::Scale, "1.5", true),
            ("455".into(), Some("454.5".into()))
        );
        assert_eq!(
            run("100 100 100", Op::Scale, "1.1", true),
            ("110 110 110".into(), None)
        );
        assert_eq!(
            run("230 200 160", Op::Add, "40 40 40", true),
            ("270 240 200".into(), None)
        );
        assert!(relative("bright", Op::Scale, "2", false).is_err());
        assert!(relative("1 2 3", Op::Add, "1 2", false).is_err());
    }
}
