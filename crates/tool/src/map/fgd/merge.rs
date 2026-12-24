//! Many FGDs read as one, as TrenchBroom 2026.2 reads them
//! (`EntityDefinitionParser.cpp`, `filterRedundantClasses` and
//! `resolveInheritance`): the last declaration of a class stands, then each
//! class takes its bases' keys. One departure: a class with a missing base
//! is left out, where TrenchBroom keeps what it has. Checked against half
//! its keys, an edit would refuse the other half.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use std::collections::{HashMap, HashSet};

use super::reader::Declared;
use super::{Class, ClassKind, Fgd, KeyDecl};

/// A declaration the merge leaves out.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Fault {
    /// Which of the merged files holds it.
    pub(super) file: usize,
    pub(super) line: usize,
    pub(super) reason: String,
    pub(super) name: String,
    /// The classes left out with it, being based on it.
    pub(super) based: Vec<String>,
}

/// One declaration among all the files'.
#[derive(Clone, Copy)]
struct Placed<'a> {
    /// Its place in the order the files are read.
    at: usize,
    file: usize,
    class: &'a Declared,
}

/// The classes `files` declare between them, a later file's over an earlier
/// one's. For a declaration left out, the one before it of that name stands.
pub(super) fn merge(files: &[&[Declared]]) -> (Fgd, Vec<Fault>) {
    let mut all = Vec::new();
    for (file, classes) in files.iter().enumerate() {
        for class in *classes {
            let at = all.len();
            all.push(Placed { at, file, class });
        }
    }
    let mut faults: Vec<Fault> = Vec::new();
    loop {
        let (standing, dropped) = Standing::of(&all);
        let broken = match standing.resolved() {
            Ok(fgd) => {
                faults.extend(dropped.into_iter().map(shares_a_name));
                faults.sort_by_key(|fault| (fault.file, fault.line));
                return (fgd, faults);
            }
            Err(broken) => broken,
        };
        let (placed, reason) = match broken {
            Broken::NoBase(placed, base) => {
                let gone = faults
                    .iter_mut()
                    .find(|fault| fault.name == *base || fault.based.contains(base));
                if let Some(fault) = gone {
                    fault.based.push(placed.class.name.clone());
                    all.retain(|held| held.at != placed.at);
                    continue;
                }
                let reason = format!("is based on `{base}`, which no FGD the tool read declares");
                (placed, reason)
            }
            Broken::Cycle(placed) => (placed, "is based on itself".to_string()),
        };
        faults.push(Fault::new(placed, &reason));
        all.retain(|held| held.at != placed.at);
    }
}

fn shares_a_name(dropped: Placed<'_>) -> Fault {
    let other = match dropped.class.kind {
        None => "point or brush class",
        Some(_) => "base class",
    };
    let reason = format!(
        "has the name of a {other}, and TrenchBroom keeps only the first of the two; give it \
         another"
    );
    Fault::new(dropped, &reason)
}

impl Fault {
    fn new(placed: Placed<'_>, reason: &str) -> Self {
        let name = placed.class.name.clone();
        Self {
            file: placed.file,
            line: placed.class.line,
            reason: format!("`{name}` {reason}"),
            name,
            based: Vec::new(),
        }
    }
}

/// Why a class does not resolve: the declaration at fault.
enum Broken<'a> {
    /// It names a base nothing declares.
    NoBase(Placed<'a>, &'a String),
    /// The last one read of those that inherit from each other.
    Cycle(Placed<'a>),
}

/// The declarations that count, by name: one base class, or a point class, a
/// brush class or both.
struct Standing<'a>(HashMap<&'a str, Vec<Placed<'a>>>);

impl<'a> Standing<'a> {
    /// The last declaration of each name and kind. Of a base class and
    /// another class of one name, the first stands; the rest are given back.
    fn of(all: &[Placed<'a>]) -> (Self, Vec<Placed<'a>>) {
        let last: HashMap<_, _> = all
            .iter()
            .map(|placed| ((&placed.class.name, placed.class.kind), placed.at))
            .collect();
        let last: HashSet<usize> = last.into_values().collect();
        let mut standing: HashMap<&str, Vec<Placed<'_>>> = HashMap::new();
        let mut dropped = Vec::new();
        for placed in all.iter().filter(|placed| last.contains(&placed.at)) {
            let named = standing.entry(placed.class.name.as_str()).or_default();
            let is_base = placed.class.kind.is_none();
            if named
                .iter()
                .any(|held| held.class.kind.is_none() || is_base)
            {
                dropped.push(*placed);
            } else {
                named.push(*placed);
            }
        }
        (Self(standing), dropped)
    }

    fn resolved(&self) -> Result<Fgd, Broken<'a>> {
        let mut classes: Vec<Placed<'a>> = self.0.values().flatten().copied().collect();
        // One order, so that a fault is found the same way on every run.
        classes.sort_unstable_by_key(|placed| placed.at);
        let mut fgd = Fgd::default();
        for placed in classes {
            if let Some(kind) = placed.class.kind {
                let class = self.inherit(placed, kind, &mut Vec::new())?;
                fgd.insert(&placed.class.name, class);
            }
        }
        Ok(fgd)
    }

    /// The declaration a class of `kind` takes for its base `name`: of a
    /// point and a brush class of that name, the one of its own kind.
    fn base(&self, name: &str, kind: ClassKind) -> Option<Placed<'a>> {
        match self.0.get(name)?.as_slice() {
            [one] => Some(*one),
            both => both
                .iter()
                .find(|placed| placed.class.kind == Some(kind))
                .copied(),
        }
    }

    /// `placed` with its bases folded in, for a class of `kind`. `chain`
    /// holds the declarations being folded above this one.
    fn inherit(
        &self,
        placed: Placed<'a>,
        kind: ClassKind,
        chain: &mut Vec<Placed<'a>>,
    ) -> Result<Class, Broken<'a>> {
        if let Some(from) = chain.iter().position(|above| above.at == placed.at) {
            let ring = chain[from..].iter().copied();
            let last = ring.max_by_key(|placed| placed.at).unwrap_or(placed);
            return Err(Broken::Cycle(last));
        }
        chain.push(placed);
        let declared = placed.class;
        let mut class = Class {
            kind,
            keys: Vec::new(),
            size: declared.size,
            model: declared.model.clone(),
        };
        for name in &declared.bases {
            let base = self.base(name, kind).ok_or(Broken::NoBase(placed, name))?;
            let base = self.inherit(base, kind, chain)?;
            for key in base.keys {
                if class.key(&key.name).is_none() {
                    class.keys.push(key);
                }
            }
            class.size = class.size.or(base.size);
            class.model = class.model.or(base.model);
        }
        for key in &declared.keys {
            declare(&mut class.keys, key);
        }
        chain.pop();
        Ok(class)
    }
}

/// Adds `key`, replacing a base's declaration of the same name in place.
fn declare(keys: &mut Vec<KeyDecl>, key: &KeyDecl) {
    match keys.iter_mut().find(|base| base.name == key.name) {
        Some(base) => *base = key.clone(),
        None => keys.push(key.clone()),
    }
}
