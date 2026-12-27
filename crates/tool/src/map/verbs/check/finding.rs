//! What `check` finds: the rules by id and severity, and one finding with the
//! objects it holds for.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::HashMap;

use crate::map::view::ObjectId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Severity {
    /// The build fails, or something placed is lost or does nothing.
    Error,
    /// Probably a mistake.
    Warning,
}

impl Severity {
    pub(super) fn noun(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// Declares [`Rule`], with each rule's id and severity, and the list of all.
macro_rules! rules {
    ($($(#[$doc:meta])* $rule:ident = $id:literal, $severity:ident;)+) => {
        /// What a finding is about. The order is the order findings print in.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub(super) enum Rule {
            $($(#[$doc])* $rule,)+
        }

        impl Rule {
            #[cfg(test)]
            pub(super) const ALL: &[Self] = &[$(Self::$rule,)+];

            /// The id a caller matches on. It outlives any message.
            pub(super) fn id(self) -> &'static str {
                match self { $(Self::$rule => $id,)+ }
            }

            pub(super) fn severity(self) -> Severity {
                match self { $(Self::$rule => Severity::$severity,)+ }
            }
        }
    };
}

rules! {
    /// The compiler rejects the map.
    Rejected = "rejected", Error;
    /// The outside reaches an entity.
    Leak = "leak", Error;
    /// A brush is no closed convex solid.
    NotSolid = "not-solid", Error;
    /// A value its key's type does not take.
    Value = "value", Error;
    /// A key the engine needs and the compiler does not ask for.
    NeededKey = "needed-key", Error;
    /// A texture with no PNG on a brush the build draws.
    MissingTexture = "missing-texture", Error;
    /// Fog volumes past the engine's cap.
    FogCap = "fog-cap", Error;
    /// Groups or layers that share a `_tb_id`.
    SharedId = "shared-id", Error;
    /// A class no FGD declares.
    UnknownClass = "unknown-class", Warning;
    /// A key the entity's class does not declare.
    UnknownKey = "unknown-key", Warning;
    /// A name or tag nothing in the map carries.
    DanglingReference = "dangling-reference", Warning;
    /// A light inside a brush.
    BuriedLight = "buried-light", Warning;
    /// A linked copy that no longer matches the others.
    ChangedCopy = "changed-copy", Warning;
    /// A linked copy the author scaled or sheared.
    ScaledCopy = "scaled-copy", Warning;
    /// A prefab instance that is not what its prefab holds now.
    Instance = "instance", Warning;
    /// Something in a prefab file that keeps it from being placed.
    UnusablePrefab = "unusable-prefab", Warning;
    /// A key TrenchBroom drops from a group or layer.
    DroppedKey = "dropped-key", Warning;
    /// A group or layer TrenchBroom drops whole.
    DroppedContainer = "dropped-container", Warning;
    /// Nothing in the map could be tested for leaks.
    LeaksUntested = "leaks-untested", Warning;
    /// A definition file the project lists does not read.
    UnreadDefinitions = "unread-definitions", Warning;
    /// A warning of the compiler's, in its words.
    CompilerWarning = "compiler-warning", Warning;
}

/// What a finding of the tool's is over, so that the compiler's own warning
/// of the same fault is not said again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Fault {
    /// A value, on document entity `entity`.
    Value {
        entity: usize,
        key: String,
        value: String,
    },
    /// A key that does not belong on document entity `entity`.
    Key {
        entity: usize,
        key: String,
    },
    /// A name nothing carries.
    Reference {
        key: String,
        name: String,
    },
    SharedId(String),
    BadContainerId,
    /// The outside reaches something.
    Unsealed,
    /// The point taken for the outside lies in solid.
    ProbeInSolid,
    FogCap,
}

/// One fault and every object it holds for.
#[derive(Debug, Clone)]
pub(super) struct Finding {
    pub(super) rule: Rule,
    /// Empty where nothing in the map has a descriptor for it; the message
    /// then says where.
    pub(super) objects: Vec<ObjectId>,
    /// How often it holds: once per object, or per line of the compiler's.
    pub(super) count: usize,
    /// What is wrong and, where the tool knows, what mends it.
    pub(super) message: String,
    pub(super) faults: Vec<Fault>,
}

/// The findings of one map. A finding that says what an earlier one of its
/// rule says joins it.
#[derive(Default)]
pub(super) struct Findings {
    held: Vec<Finding>,
    places: HashMap<(Rule, String), usize>,
}

impl Findings {
    pub(super) fn add(&mut self, rule: Rule, object: ObjectId, message: impl Into<String>) {
        self.push(rule, vec![object], 1, message.into(), None);
    }

    /// [`Findings::add`] over a fault the compiler may name too.
    pub(super) fn add_fault(
        &mut self,
        rule: Rule,
        object: Option<ObjectId>,
        message: impl Into<String>,
        fault: Fault,
    ) {
        let objects = object.into_iter().collect();
        self.push(rule, objects, 1, message.into(), Some(fault));
    }

    pub(super) fn push(
        &mut self,
        rule: Rule,
        objects: Vec<ObjectId>,
        count: usize,
        message: String,
        fault: Option<Fault>,
    ) {
        let place = *self
            .places
            .entry((rule, message))
            .or_insert_with_key(|(rule, message)| {
                self.held.push(Finding {
                    rule: *rule,
                    objects: Vec::new(),
                    count: 0,
                    message: message.clone(),
                    faults: Vec::new(),
                });
                self.held.len() - 1
            });
        let finding = &mut self.held[place];
        finding.count += count;
        finding.objects.extend(objects);
        finding.faults.extend(fault);
    }

    /// The faults of every finding so far.
    pub(super) fn faults(&self) -> impl Iterator<Item = &Fault> {
        self.held.iter().flat_map(|finding| &finding.faults)
    }

    /// Every finding, errors first, by rule, then as found, each object once.
    pub(super) fn sorted(mut self) -> Vec<Finding> {
        for finding in &mut self.held {
            let mut seen = std::collections::HashSet::new();
            finding.objects.retain(|object| seen.insert(*object));
        }
        self.held.sort_by_key(|finding| finding.rule);
        self.held
    }
}
