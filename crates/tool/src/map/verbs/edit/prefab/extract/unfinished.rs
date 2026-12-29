//! What an author is told where `extract` wrote the prefab and then could not
//! write the map.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use super::super::super::Session;
use super::Plan;
use crate::map::document::Document;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::Source;
use crate::map::view::{ObjectId, View};

impl Plan {
    /// The way on from a map at `file` still as `first` holds it, beside the
    /// prefab `source`, whose file is `shown`.
    pub(super) fn unfinished(
        &self,
        session: &Session<'_>,
        file: &Path,
        source: &Source,
        first: &Document,
        shown: &str,
    ) -> String {
        if self.over.is_none() {
            return format!("Prefab {shown} was written: delete it before you run this again.");
        }
        let view = View::of(first);
        let copies: Vec<Option<ObjectId>> = self
            .twins
            .iter()
            .map(|twin| {
                let node = session.index.view.node_of(ObjectId::Group(twin.group))?;
                view.object_at(node)
            })
            .collect();
        let edited = source.edited(&view, &self.prefab, file, &session.opening.definitions);
        let (own, others): (Vec<_>, Vec<_>) = edited.into_iter().partition(|link| {
            let mut link = link.iter();
            link.any(|&group| copies.contains(&Some(ObjectId::Group(group))))
        });
        let map = shell_word(&session.opening.input.typed);
        let update = format!("update-prefabs {} {map}", self.prefab);
        let way = match (own.is_empty(), others.len()) {
            (true, _) => format!("`{update}` finishes this map."),
            (false, 0) => format!("`{update} --overwrite` finishes this map."),
            (false, count) => format!(
                "`{update} --overwrite` finishes this map, and drops the edit of {count} other \
                 edited link{} of `{}` there; run `check {map}` first, which names the command \
                 that keeps each.",
                if count == 1 { "" } else { "s" },
                self.prefab
            ),
        };
        format!("The edit is safe in prefab {shown}, which was written; {way}")
    }
}
