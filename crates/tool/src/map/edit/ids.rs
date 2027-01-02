//! The ids a run gives new groups and layers, and new links: the next after
//! the highest `_tb_id` the map holds, and a version 4 UUID.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::OnceCell;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};

use crate::map::document::{Document, NodeId};
use crate::map::view::View;
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY, parse_id};

/// Where a layer stands in TrenchBroom's list.
pub(crate) const SORT_INDEX_KEY: &str = "_tb_layer_sort_index";

/// Those TrenchBroom gives the groups it duplicates (`WorldNode.cpp`
/// `doDescendantWasAdded`, `LinkedGroupUtils.cpp`
/// `copyAndSetLinkIdsBeforeAddingNodes`).
pub(crate) struct Ids<'a> {
    /// The highest id in the map: one a group or layer holds, or one a
    /// member names though nothing holds it, which a new group would adopt.
    highest: u64,
    /// How many groups hold each link id, those made so far included.
    links: HashMap<String, usize>,
    /// What minted link ids derive from, hashed once an id is minted: the
    /// text of the map as read, and the words of the run, so that two edits
    /// of one map mint different ones.
    before: &'a Document,
    words: String,
    seed: OnceCell<blake3::Hash>,
    minted: u64,
}

impl<'a> Ids<'a> {
    /// The ids of `document`, which a run of `words` made of `before`.
    pub(crate) fn of(document: &Document, before: &'a Document, words: String) -> Self {
        let values = |key: &'static str| {
            document
                .entities
                .iter()
                .filter_map(move |entity| entity.property(key))
        };
        Self {
            highest: [ID_KEY, GROUP_KEY, LAYER_KEY]
                .into_iter()
                .flat_map(values)
                .filter_map(parse_id)
                .max()
                .unwrap_or(0),
            // A blank id links nothing.
            links: values(LINK_KEY).filter(|id| !id.is_empty()).fold(
                HashMap::new(),
                |mut links, id| {
                    *links.entry(id.to_string()).or_default() += 1;
                    links
                },
            ),
            before,
            words,
            seed: OnceCell::new(),
            minted: 0,
        }
    }

    /// The next `_tb_id`, which groups and layers share. `what` takes it, as
    /// in "new layer".
    pub(crate) fn next(&mut self, what: &str) -> Result<u64, String> {
        self.highest = self.highest.checked_add(1).ok_or_else(|| {
            format!(
                "the map holds or names the highest _tb_id there is; no {what} can take the next"
            )
        })?;
        Ok(self.highest)
    }

    /// Count `id` among those the map holds.
    pub(crate) fn hold_id(&mut self, id: u64) {
        self.highest = self.highest.max(id);
    }

    /// A link id the map has never held, in TrenchBroom's form: a version 4 UUID.
    /// It derives from the map and the run's words, so a dry run gives the ids
    /// the run writes.
    pub(crate) fn link(&mut self) -> String {
        let seed = *self.seed.get_or_init(|| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(self.before.print().as_bytes());
            hasher.update(b"\0");
            hasher.update(self.words.as_bytes());
            hasher.finalize()
        });
        loop {
            let mut hasher = blake3::Hasher::new_keyed(seed.as_bytes());
            hasher.update(&self.minted.to_le_bytes());
            self.minted += 1;
            let mut id = [0; 16];
            id.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
            id[6] = id[6] & 0x0f | 0x40;
            id[8] = id[8] & 0x3f | 0x80;
            let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
            let text = [
                &hex[..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..],
            ]
            .join("-");
            if let Entry::Vacant(free) = self.links.entry(text.clone()) {
                free.insert(0);
                return text;
            }
        }
    }

    /// Whether a group holds link id `id`.
    pub(crate) fn holds(&self, id: &str) -> bool {
        self.links.contains_key(id)
    }

    /// Whether more than one group holds link id `id`.
    pub(crate) fn shared(&self, id: &str) -> bool {
        self.links.get(id).is_some_and(|&holders| holders > 1)
    }

    /// Count one more group that holds link id `id`.
    pub(crate) fn hold(&mut self, id: &str) {
        *self.links.entry(id.to_string()).or_default() += 1;
    }
}

/// The sort index of a layer after all others: one past the last, or 0 for
/// the first. `None` when a layer has no index TrenchBroom keeps: it puts
/// those after every layer that has one, in file order, so only a new layer
/// without one still comes last. `counts` is whether a layer stands in that
/// order yet.
pub(crate) fn next_sort_index(view: &View<'_>, counts: impl Fn(NodeId) -> bool) -> Option<i32> {
    let mut taken = BTreeSet::new();
    for source in view.layers.iter().filter_map(|layer| layer.source) {
        let layer = &view.document.entities[source];
        if !counts(layer.id) {
            continue;
        }
        let index = layer.property(SORT_INDEX_KEY).and_then(parse_sort_index)?;
        if !taken.insert(index) {
            return None;
        }
    }
    match taken.last() {
        Some(last) => last.checked_add(1).filter(|&next| next < i32::MAX),
        None => Some(0),
    }
}

/// A sort index as TrenchBroom parses it, any trailing text ignored. `None`
/// for one it replaces on load: below 0, or the largest `int`.
fn parse_sort_index(text: &str) -> Option<i32> {
    let rest = text.trim_start();
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    rest[..digits]
        .parse()
        .ok()
        .filter(|&index| index < i32::MAX)
}
