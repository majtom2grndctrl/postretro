//! What neither side can have without the other losing something.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeMap, BTreeSet};

use crate::map::three_way::subject::Who;

/// Why an object cannot merge.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fault {
    /// Both gave a key, each another value.
    Key(String),
    /// Both reshaped or retextured a brush.
    Body,
    /// Each put it in another group, layer or brush entity.
    Home,
    /// Each put it on another link.
    Link,
    /// Each moved it whole, elsewhere.
    Moved,
    /// One removed it, and the other changed it, or something in it.
    Gone(Who),
    /// One moved it whole or moved each thing in it, and nothing says which,
    /// and the other changed something in it.
    Unsure(Who),
    /// A side may have moved it to another group or layer, or taken it out and
    /// made one like it there. The other changed it.
    Elsewhere(Who),
    /// Copies of one link, or groups of one name, and nothing says which
    /// became which on one side, where the other changed one of them.
    Mixed(Who),
    /// One put it into the other, and the other into it.
    Nested,
    /// Copies of one link that would hold unlike things.
    Copies,
    /// Both took it out, and did not put the same in for it.
    Replaced,
    /// Each side added one of its name in one place, and not alike.
    AddedTwice,
    /// An instance that is not as its name says, and both changed it.
    /// `missing` names the textures in it that have no file here, by which it
    /// may be told wrongly.
    Edited { missing: Vec<String> },
    /// One gave this key a value that the version of the other has nothing to
    /// hold.
    Value(Who, String),
    /// The common versions of the two sides say unlike things of it: one side
    /// may have put back what the two had merged.
    Undone,
    /// Both took brushes out of it, and none is left.
    Emptied,
    /// What one did to it cannot go where the other put it.
    Unwritable(String),
}

/// Objects that only merge together, and why they do not.
#[derive(Debug, Clone, Default)]
pub(crate) struct Conflict {
    /// Every object in it, by its number.
    pub(in crate::map::three_way) subjects: Vec<usize>,
    pub(in crate::map::three_way) faults: Vec<(usize, Fault)>,
}

/// Objects joined into conflicts.
pub(in crate::map::three_way) struct Conflicts {
    parent: Vec<usize>,
    faults: BTreeMap<usize, BTreeSet<Fault>>,
}

impl Conflicts {
    pub(in crate::map::three_way) fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
            faults: BTreeMap::new(),
        }
    }

    fn root(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    /// Settle `a` and `b` together; whether they were apart.
    pub(in crate::map::three_way) fn join(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        self.parent[a.max(b)] = a.min(b);
        a != b
    }

    /// Whether `fault` is new.
    pub(in crate::map::three_way) fn fault(&mut self, subject: usize, fault: Fault) -> bool {
        self.faults.entry(subject).or_default().insert(fault)
    }

    /// The conflicts, in the order of their first objects.
    pub(in crate::map::three_way) fn all(&mut self) -> Vec<Conflict> {
        let mut found: BTreeMap<usize, Conflict> = BTreeMap::new();
        for (subject, faults) in self.faults.clone() {
            let root = self.root(subject);
            let conflict = found.entry(root).or_default();
            conflict
                .faults
                .extend(faults.into_iter().map(|fault| (subject, fault)));
        }
        for subject in 0..self.parent.len() {
            let root = self.root(subject);
            if let Some(conflict) = found.get_mut(&root) {
                conflict.subjects.push(subject);
            }
        }
        found.into_values().collect()
    }
}
