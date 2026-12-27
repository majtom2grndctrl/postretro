//! The ids a copied group takes, as TrenchBroom's Duplicate gives them, and
//! those of a new group or layer.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::OnceCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use super::Session;
use super::copies::{Kind, Member};
use crate::map::document::{Document, NodeId};
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY, parse_id};

/// The ids a run gives new groups and layers, new links, and copies: those
/// TrenchBroom gives the groups it duplicates (`WorldNode.cpp`
/// `doDescendantWasAdded`, `LinkedGroupUtils.cpp`
/// `copyAndSetLinkIdsBeforeAddingNodes`).
pub(super) struct GroupIds<'a> {
    /// The highest id in the map: one a group or layer holds, or one a
    /// member names though nothing holds it, which a new group would adopt.
    highest: u64,
    /// How many groups hold each link id, copies made so far included.
    links: HashMap<String, usize>,
    /// What minted link ids derive from, hashed once an id is minted: the
    /// text of the map as read, and the words of the run, so that two edits
    /// of one map mint different ones.
    before: &'a Document,
    words: String,
    seed: OnceCell<blake3::Hash>,
    minted: u64,
}

impl<'a> GroupIds<'a> {
    /// The ids of the run's working tree as it is now.
    pub(super) fn of(session: &Session<'a>) -> Self {
        let document = &session.run.doc;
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
            before: session.opening.document(),
            words: session.words.clone(),
            seed: OnceCell::new(),
            minted: 0,
        }
    }

    /// Give group `group` of `members`, and each group in it first, the next
    /// `_tb_id`.
    pub(super) fn number(
        &mut self,
        members: &[Member],
        group: NodeId,
        numbers: &mut HashMap<NodeId, u64>,
    ) -> Result<(), String> {
        for member in members {
            if member.kind == Kind::Group && member.id != group && member.parent == Some(group) {
                self.number(members, member.id, numbers)?;
            }
        }
        numbers.insert(group, self.next("copied group")?);
        Ok(())
    }

    /// The next `_tb_id`, which groups and layers share. `what` takes it, as
    /// in "new layer".
    pub(super) fn next(&mut self, what: &str) -> Result<u64, String> {
        self.highest = self.highest.checked_add(1).ok_or_else(|| {
            format!(
                "the map holds or names the highest _tb_id there is; no {what} can take the next"
            )
        })?;
        Ok(self.highest)
    }

    /// A link id the map has never held, in TrenchBroom's form: a version 4 UUID.
    /// It derives from the map and the run's words, so a dry run gives the ids
    /// the run writes.
    pub(super) fn link(&mut self) -> String {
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

    /// Whether more than one group holds link id `id`.
    pub(super) fn shared(&self, id: &str) -> bool {
        self.links.get(id).is_some_and(|&holders| holders > 1)
    }

    /// Count one more group that holds link id `id`.
    pub(super) fn hold(&mut self, id: &str) {
        *self.links.entry(id.to_string()).or_default() += 1;
    }
}
