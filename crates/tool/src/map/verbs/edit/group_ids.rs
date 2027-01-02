//! The ids a copied group takes, as TrenchBroom's Duplicate gives them, and
//! those of a new group or layer.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use super::Session;
use super::copies::{Kind, Member};
use crate::map::document::NodeId;
use crate::map::edit::ids::Ids;

/// The ids of a session's working tree.
pub(super) struct GroupIds<'a>(Ids<'a>);

impl<'a> GroupIds<'a> {
    /// The ids of the run's working tree as it is now.
    pub(super) fn of(session: &Session<'a>) -> Self {
        let words = session.words.clone();
        Self(Ids::of(&session.run.doc, session.opening.document(), words))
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
}

impl<'a> Deref for GroupIds<'a> {
    type Target = Ids<'a>;

    fn deref(&self) -> &Ids<'a> {
        &self.0
    }
}

impl DerefMut for GroupIds<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
