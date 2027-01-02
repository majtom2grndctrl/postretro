//! How near an instance is to what a rebuild of it leaves, and what to tell
//! its author where that is not all the way.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use crate::map::dialect::Dialect;
use crate::map::document::NodeId;

/// How near one instance is to what a rebuild of it leaves.
#[derive(Default)]
pub(crate) struct Fit {
    /// It holds what its prefab does, and matches its version.
    pub(crate) sound: bool,
    /// It holds more that may have been rounded than a version is told by.
    pub(crate) past_telling: bool,
    /// Each facing key a turn rounded so far that only the prefab as it
    /// stands tells which value it was, with its entity. The instance reads
    /// as edited once the prefab gives that entity another facing, and only
    /// then.
    pub(crate) rounded: Vec<(NodeId, &'static str)>,
}

impl Fit {
    /// What to tell of the instance `named`, in a map of `dialect`; `describe`
    /// names an entity.
    pub(crate) fn notes(
        &self,
        named: &str,
        dialect: Option<Dialect>,
        describe: &dyn Fn(NodeId) -> String,
    ) -> Vec<String> {
        let mut notes = Vec::new();
        if self.past_telling {
            notes.push(format!(
                "{named} holds more that a turn may have rounded than the tool tells a version \
                 by, so it may read as edited once the prefab changes"
            ));
        } else if !self.sound {
            notes.push(match dialect {
                Some(Dialect::Standard) => format!(
                    "{named} loses a texture alignment that a Standard map cannot state off the \
                     quarter turns, so it may read as edited once the prefab changes"
                ),
                _ => format!(
                    "{named} holds a texture alignment a little off the prefab's, so it may read \
                     as edited once the prefab changes"
                ),
            });
        }
        let held: Vec<String> = self
            .rounded
            .iter()
            .take(FACINGS_NAMED)
            .map(|&(entity, key)| format!("`{key}` of {}", describe(entity)))
            .collect();
        if !held.is_empty() {
            let more = match self.rounded.len() - held.len() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            notes.push(format!(
                "{named} stands off the quarter turns, where a facing is rounded to whole degrees \
                 as TrenchBroom rounds it: {}{more}. It may read as edited once the prefab \
                 changes that facing",
                held.join(", ")
            ));
        }
        notes
    }
}

/// How many facings a note names.
const FACINGS_NAMED: usize = 3;
