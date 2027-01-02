//! Which instances `extract --adopt` takes as they stand, for a message to
//! name one.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use super::super::super::Links;
use super::super::twins::twins;
use super::{named_apart, refuse_nested};
use crate::map::edit::lock::Locks;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::prefab::{placed, refused_in};
use crate::map::view::ObjectId;

/// The tests of [`super::plan`] that go by the copies of an instance and by
/// where they stand, each thing it takes to run them read on first use.
pub(crate) struct Takes<'t> {
    index: &'t Index<'t>,
    file: &'t str,
    definitions: &'t Rc<Definitions>,
    links: OnceCell<Links>,
    locks: OnceCell<Locks>,
    /// The groups it takes none of, as it does not take a copy of theirs.
    refused: RefCell<HashSet<usize>>,
}

impl<'t> Takes<'t> {
    pub(crate) fn new(
        index: &'t Index<'t>,
        file: &'t str,
        definitions: &'t Rc<Definitions>,
    ) -> Self {
        Self {
            index,
            file,
            definitions,
            links: OnceCell::new(),
            locks: OnceCell::new(),
            refused: RefCell::default(),
        }
    }

    /// Whether nothing but what `group` itself holds can speak against it.
    pub(crate) fn takes(&self, group: usize) -> bool {
        if self.refused.borrow().contains(&group) {
            return false;
        }
        let view = &self.index.view;
        let links = self
            .links
            .get_or_init(|| Links::of(view, self.definitions, |_| String::new()));
        let Ok(twins) = twins(view, links, group) else {
            return false;
        };
        let locks = self.locks.get_or_init(|| Locks::of(self.index));
        let is_free = |group: usize| {
            let object = ObjectId::Group(group);
            locks.own(self.index, object).is_none() && locks.object(self.index, object).is_empty()
        };
        let refused = |group: usize| !refused_in(self.index, self.file, group).is_empty();
        let mut copies = twins.iter().map(|twin| twin.group);
        let taken = refuse_nested(view, links, group).is_ok()
            && copies.clone().all(|copy| placed(view, copy).is_ok() && is_free(copy))
            && named_apart(view, &twins).is_empty()
            // What the instance has against it is told with the command.
            && (refused(group) || !copies.any(refused));
        if !taken {
            self.refused
                .borrow_mut()
                .extend(twins.iter().map(|twin| twin.group));
        }
        taken
    }
}
