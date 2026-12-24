//! Many FGDs read as one, as TrenchBroom 2026.2 reads them
//! (`EntityDefinitionParser.cpp`, `filterRedundantClasses` and
//! `resolveInheritance`): the last declaration of a class stands, then each
//! class takes its bases' keys. Two departures: a class with a missing base,
//! or based on itself, is left out, where TrenchBroom keeps what it has.
//! Checked against half its keys, an edit would refuse the other half.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

use std::collections::{HashMap, HashSet};

use super::reader::Declared;
use super::{Class, ClassKind, Fgd, KeyDecl};

/// A declaration the merge leaves out, and what follows from it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Fault {
    /// Which of the merged files holds it.
    pub(super) file: usize,
    pub(super) line: usize,
    pub(super) reason: String,
    pub(super) name: String,
    /// The others left out for the same reason: they are based on it, or on
    /// the base it misses.
    pub(super) others: Vec<String>,
    /// The classes that stand on an earlier declaration of one left out.
    pub(super) on_earlier: Vec<String>,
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
    // The fault each name went with: a declaration's, or a base's that no
    // file declares.
    let mut went: HashMap<&str, usize> = HashMap::new();
    loop {
        let (standing, dropped) = Standing::of(&all);
        let broken = match standing.order() {
            Ok(order) => {
                faults.extend(dropped.into_iter().map(shares_a_name));
                for fault in &mut faults {
                    fault.on_earlier = standing.on(&order, fault);
                }
                faults.sort_by_key(|fault| (fault.file, fault.line));
                return (standing.folded(&order), faults);
            }
            Err(broken) => broken,
        };
        let mut gone = HashSet::new();
        match broken {
            Broken::NoBase(missing) => {
                for (placed, base) in missing {
                    if !gone.insert(placed.at) {
                        continue;
                    }
                    let name = placed.class.name.as_str();
                    let fault = *went.entry(base).or_insert_with(|| {
                        let reason =
                            format!("is based on `{base}`, which no FGD the tool read declares");
                        faults.push(Fault::new(placed, &reason));
                        faults.len() - 1
                    });
                    if faults[fault].name != name {
                        faults[fault].others.push(name.to_string());
                    }
                    went.entry(name).or_insert(fault);
                }
            }
            Broken::Cycle(placed) => {
                gone.insert(placed.at);
                went.entry(&placed.class.name).or_insert(faults.len());
                faults.push(Fault::new(placed, "is based on itself"));
            }
        }
        all.retain(|held| !gone.contains(&held.at));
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
            others: Vec::new(),
            on_earlier: Vec::new(),
        }
    }
}

/// Why the standing classes do not all resolve.
enum Broken<'a> {
    /// Each declaration that names a base nothing declares, in the order
    /// read, and that base.
    NoBase(Vec<(Placed<'a>, &'a str)>),
    /// The last one read of those that inherit from each other.
    Cycle(Placed<'a>),
}

/// A declaration as a class of one kind inherits it: which declaration a
/// base's name means can hang on the kind.
type Link<'a> = (Placed<'a>, ClassKind);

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

    /// The point and brush classes and every base they reach, each after its
    /// bases.
    fn order(&self) -> Result<Vec<Link<'a>>, Broken<'a>> {
        let mut classes: Vec<Placed<'a>> = self.0.values().flatten().copied().collect();
        // One order, so that a fault is found the same way on every run.
        classes.sort_unstable_by_key(|placed| placed.at);
        let mut walk = Walk::default();
        for placed in classes {
            if let Some(kind) = placed.class.kind {
                self.visit((placed, kind), &mut walk);
            }
        }
        if !walk.missing.is_empty() {
            walk.missing.sort_by_key(|(placed, _)| placed.at);
            return Err(Broken::NoBase(walk.missing));
        }
        match walk.cycle {
            Some(last) => Err(Broken::Cycle(last)),
            None => Ok(walk.order),
        }
    }

    fn visit(&self, link: Link<'a>, walk: &mut Walk<'a>) {
        let (placed, kind) = link;
        if !walk.seen.insert((placed.at, kind)) {
            if let Some(from) = walk.chain.iter().position(|above| above.at == placed.at) {
                let ring = walk.chain[from..].iter().copied();
                walk.cycle = walk.cycle.or_else(|| ring.max_by_key(|placed| placed.at));
            }
            return;
        }
        walk.chain.push(placed);
        for name in &placed.class.bases {
            match self.base(name, kind) {
                Some(base) => self.visit((base, kind), walk),
                None => walk.missing.push((placed, name)),
            }
        }
        walk.chain.pop();
        walk.order.push(link);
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

    /// The classes with their bases folded in, from what [`Self::order`]
    /// gave.
    fn folded(&self, order: &[Link<'a>]) -> Fgd {
        let mut folded: HashMap<(usize, ClassKind), Class> = HashMap::new();
        for &(placed, kind) in order {
            let declared = placed.class;
            let mut class = Class {
                kind,
                keys: Vec::new(),
                size: declared.size,
                model: declared.model.clone(),
            };
            let bases = declared.bases.iter();
            let bases = bases.filter_map(|name| self.base(name, kind));
            for base in bases.filter_map(|base| folded.get(&(base.at, kind))) {
                for key in &base.keys {
                    if class.key(&key.name).is_none() {
                        class.keys.push(key.clone());
                    }
                }
                class.size = class.size.or(base.size);
                class.model = class.model.or_else(|| base.model.clone());
            }
            for key in &declared.keys {
                declare(&mut class.keys, key);
            }
            folded.insert((placed.at, kind), class);
        }
        let mut fgd = Fgd::default();
        for &(placed, kind) in order {
            if placed.class.kind == Some(kind)
                && let Some(class) = folded.remove(&(placed.at, kind))
            {
                fgd.insert(&placed.class.name, class);
            }
        }
        fgd
    }

    /// The point and brush classes based, at any depth, on an earlier
    /// declaration of a name `fault` left out.
    fn on(&self, order: &[Link<'a>], fault: &Fault) -> Vec<String> {
        let gone: HashSet<&str> = std::iter::once(&fault.name)
            .chain(&fault.others)
            .map(String::as_str)
            .filter(|name| self.0.contains_key(name))
            .collect();
        if gone.is_empty() {
            return Vec::new();
        }
        let mut reached = HashSet::new();
        let mut classes = Vec::new();
        for &(placed, kind) in order {
            let on = placed.class.bases.iter().any(|name| {
                let base = self.base(name, kind);
                gone.contains(name.as_str())
                    || base.is_some_and(|base| reached.contains(&(base.at, kind)))
            });
            if on {
                reached.insert((placed.at, kind));
                if placed.class.kind == Some(kind) {
                    classes.push(placed.class.name.clone());
                }
            }
        }
        classes
    }
}

/// A walk down the bases of each class.
#[derive(Default)]
struct Walk<'a> {
    seen: HashSet<(usize, ClassKind)>,
    /// The declarations above the one at hand.
    chain: Vec<Placed<'a>>,
    order: Vec<Link<'a>>,
    missing: Vec<(Placed<'a>, &'a str)>,
    /// The last one read of the first ring found.
    cycle: Option<Placed<'a>>,
}

/// Adds `key`, replacing a base's declaration of the same name in place.
fn declare(keys: &mut Vec<KeyDecl>, key: &KeyDecl) {
    match keys.iter_mut().find(|base| base.name == key.name) {
        Some(base) => *base = key.clone(),
        None => keys.push(key.clone()),
    }
}
