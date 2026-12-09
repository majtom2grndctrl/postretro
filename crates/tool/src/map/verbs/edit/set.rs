//! `set` and `unset`: entity keys, absolute or relative, checked against
//! the engine FGD.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::fmt::Write as _;
use std::path::Path;

use super::{
    Common, Notes, Opening, Seams, check_lock, conclude, entity_node, open, path_and_rest, refused,
};
use crate::map::document::Entity;
use crate::map::edit::Transaction;
use crate::map::edit::decimal::Decimal;
use crate::map::edit::lock::Locks;
use crate::map::fgd::{self, KeyType, ValueCheck};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::meta::{NAME_KEY, REGION_CLASS};
use crate::map::output::Output;
use crate::map::select;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};

/// How an assignment changes a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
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
struct Assignment {
    key: String,
    op: Op,
    value: String,
}

impl Assignment {
    fn typed(&self) -> String {
        format!("{}{}{}", self.key, self.op.sign(), self.value)
    }
}

/// `key=value`, `key*=value` or `key+=value`, where `key` is a bare key
/// name. A selection term never reads that way: every term that holds `=`
/// starts with a prefix such as `key:`.
fn assignment(word: &str) -> Option<Assignment> {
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
fn owned(key: &str) -> Option<&'static str> {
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

/// Text the map format cannot hold in a key or value.
fn unwritable(text: &str) -> bool {
    text.contains(['"', '\n', '\r'])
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
        if unwritable(&assignment.value) {
            return Err(usage(format!(
                "`{}`: a key value cannot hold a double quote or a line break",
                assignment.typed()
            )));
        }
    }
    let opening = open(&path)?;
    let common = Common::of(args);
    let undeclared = args.switch("--undeclared");
    edit_entities(
        &opening,
        args,
        seams,
        &terms,
        &common,
        |run, entity, index, object, notes, problems| {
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
                let decl = class.and_then(|class| class.key(key));
                if let Some(class) = class
                    && decl.is_none()
                    && !undeclared
                {
                    let mut problem =
                        format!("{descriptor}: `{classname}` declares no key `{key}`");
                    let close = fgd::close_keys(class, key);
                    if !close.is_empty() {
                        let quoted: Vec<String> =
                            close.iter().map(|name| format!("`{name}`")).collect();
                        let _ = write!(problem, "; did you mean {}?", quoted.join(", "));
                    }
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
    let common = Common::of(args);
    edit_entities(
        &opening,
        args,
        seams,
        &terms,
        &common,
        |run, entity, index, object, _, problems| {
            let descriptor = shell_word(index.descriptor(object)).into_owned();
            match run.unset_key(entity.id, &key) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    let mut problem = format!("{descriptor} has no key `{key}`");
                    let close = select::suggest::close_matches(
                        &key,
                        entity.properties.iter().map(|(name, _)| name.as_str()),
                    );
                    if !close.is_empty() {
                        let quoted: Vec<String> =
                            close.iter().map(|name| format!("`{name}`")).collect();
                        let _ = write!(problem, "; did you mean {}?", quoted.join(", "));
                    }
                    problems.push(problem);
                }
                Err(reason) => problems.push(format!("{descriptor}: {reason}")),
            }
        },
    )
}

/// Select entities once as read, apply `edit` to each in file order, and
/// conclude. `edit` gets the working tree, the entity as read, the index
/// as read and its object, the run's notes, and the problems that refuse
/// the run; every problem across every object refuses the run together.
fn edit_entities(
    opening: &Opening,
    args: &Args,
    seams: &Seams<'_>,
    terms: &[String],
    common: &Common,
    mut edit: impl FnMut(
        &mut Transaction<'_>,
        &Entity,
        &Index<'_>,
        crate::map::view::ObjectId,
        &mut Notes,
        &mut Vec<String>,
    ),
) -> Result<Output, Refusal> {
    let document = &opening.input.maps[0].document;
    let index = Index::build(document);
    let objects = super::select(&opening.input, &index, terms, args.all)?;
    let mut run = Transaction::new(document);
    let mut notes = Notes::default();
    let mut problems = Vec::new();
    let locks = Locks::of(&index);
    for object in objects {
        check_lock(&locks, &index, object, common, &mut notes, &mut problems);
        let Some(id) = entity_node(&index, object) else {
            problems.push(format!(
                "{} is not an entity; keys belong to entities",
                shell_word(index.descriptor(object))
            ));
            continue;
        };
        let entity = document
            .entities
            .iter()
            .find(|entity| entity.id == id)
            .expect("a selected entity is in the document");
        edit(&mut run, entity, &index, object, &mut notes, &mut problems);
        // No `map_region` may take a locked region's name.
        let renamed = run
            .entity(id)
            .and_then(|working| working.property(NAME_KEY))
            .filter(|&name| Some(name) != entity.property(NAME_KEY));
        if entity.classname() == REGION_CLASS
            && let Some(name) = renamed
            && locks.names_locked(&index, name)
        {
            problems.push(format!(
                "{} cannot take the name `{name}`: that names a locked region",
                shell_word(index.descriptor(object))
            ));
        }
    }
    if problems.is_empty() {
        super::refs::guard(
            &mut run,
            &index,
            Path::new(&opening.input.typed),
            &locks,
            common,
            &mut notes,
            &mut problems,
        );
    }
    if !problems.is_empty() {
        return Err(refused(&opening.input, &problems));
    }
    conclude(opening, &index, run, notes, common, seams)
}

/// `current op operand`: one operand applies to every number of `current`;
/// several apply component by component. With `whole`, each result rounds
/// to the nearest whole number, halves away from zero, and the exact
/// result comes back beside it when any component rounded.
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
