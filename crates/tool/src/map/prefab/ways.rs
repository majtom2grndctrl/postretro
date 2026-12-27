//! What a caller is told of an instance that is not current: its state, and
//! the command that mends it, the one that keeps an edit first.

use super::library::{Library, Unusable};
use super::state::{Copy, Edit, InstanceLink, State};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::view::ObjectId;

impl InstanceLink {
    /// The copies that make the link what it is, by group.
    pub(crate) fn at_fault(&self) -> Vec<usize> {
        let at_fault = self.copies.iter().filter(|copy| copy.state == self.state);
        at_fault.map(|copy| copy.group).collect()
    }

    /// What is wrong with the link, of the map at `file`, and what mends it;
    /// `None` for a current one.
    pub(crate) fn says(&self, index: &Index<'_>, file: &str, library: &Library) -> Option<String> {
        let prefab = &self.prefab;
        let map = shell_word(file);
        match (&self.present, self.state) {
            (Err(unusable), _) => {
                let path = library.shown(prefab);
                Some(self.without_prefab(index, &map, &path, unusable))
            }
            (Ok(_), State::Outdated) => Some(format!(
                "outdated: prefab `{prefab}` has changed since this instance was made; \
                 `update-prefabs {prefab} {map}` rebuilds it in place and keeps its protected \
                 values"
            )),
            (Ok(_), State::Edited) => Some(self.edited(index, &map)),
            (Ok(_), State::NoUsablePrefab | State::Current) => None,
        }
    }

    /// Whether `extract --overwrite` of `group` would save the edits in it.
    pub(crate) fn saves(&self, group: usize) -> bool {
        let sound = |copy: &Copy| !copy.edit.as_ref().is_some_and(Edit::holds_back);
        self.copies.iter().all(sound)
            && self
                .copies
                .iter()
                .any(|copy| copy.group == group && self.names_present(copy))
    }

    fn names_present(&self, copy: &Copy) -> bool {
        self.present.as_ref().ok() == copy.version.as_ref()
    }

    fn without_prefab(
        &self,
        index: &Index<'_>,
        map: &str,
        path: &str,
        unusable: &Unusable,
    ) -> String {
        let prefab = &self.prefab;
        let first = self.copies.first().map_or(0, |copy| copy.group);
        let first = index.shell_descriptor(ObjectId::Group(first));
        let path_word = shell_word(path);
        let why = match unusable {
            Unusable::Missing => format!(
                "there is no file {path}. Get it back from git; failing that, `extract {map} \
                 {first} --name <new name> --pivot <x,y,z>` makes a prefab of this instance, \
                 `place` puts that where each other one stands, with its values and turn, and \
                 `remove` takes the old one away"
            ),
            Unusable::Unread(why) => format!(
                "{path} does not read as a map: {why}. Mend that file, or get it back from git"
            ),
            Unusable::OtherFormat { prefab, map } => format!(
                "{path} is in format {} and this map in {}; only the author can bring them \
                 together, since TrenchBroom converts what is pasted from one map into another",
                prefab.header_name(),
                map.header_name()
            ),
            Unusable::Refused(why) => format!(
                "in {path_word}, {why}. `check {path_word}` lists all that keeps it from use"
            ),
        };
        format!(
            "no usable prefab: the map builds as it is, but nothing can update an instance of \
             `{prefab}`: {why}"
        )
    }

    fn edited(&self, index: &Index<'_>, map: &str) -> String {
        // The first that holds its link back, else the first.
        let edited = self.copies.iter().rev().filter(|copy| copy.edit.is_some());
        let Some(copy) = edited.max_by_key(|copy| copy.edit.as_ref().is_some_and(Edit::holds_back))
        else {
            return "edited".to_string();
        };
        let named = index.shell_descriptor(ObjectId::Group(copy.group));
        let prefab = &self.prefab;
        // Where another copy is sound, parting this one frees the rest.
        let parted = if self.copies.len() > 1 {
            format!("`unlink {map} {named}` parts it from the others on its link; then ")
        } else {
            String::new()
        };
        let anew = format!(
            "{parted}`extract {map} {named} --name <new name> --pivot <x,y,z>` keeps what it \
             holds, or `place` a new instance with its values and `remove` this one"
        );
        match &copy.edit {
            Some(Edit::Content { off_axes }) => {
                let keep = self.keeping(copy, map, &named);
                let doubt = if *off_axes {
                    " Off the quarter turns a Standard map does not keep every texture \
                     alignment, so this may be no edit at all."
                } else {
                    ""
                };
                format!(
                    "edited: {named} holds what neither prefab `{prefab}` nor the version in its \
                     name does. {keep}; `update-prefabs {prefab} {map} --overwrite` drops the \
                     edit, and that of every edited instance of `{prefab}` there.{doubt}"
                )
            }
            Some(Edit::Renamed(name)) => format!(
                "edited: {named} is named \"{name}\", which names no prefab, and is on a link of \
                 instances of `{prefab}`. `unlink {map} {named}` leaves it a group of its own \
                 under that name; `update-prefabs {prefab} {map} --overwrite` gives it back the \
                 instance's name and content"
            ),
            Some(Edit::OtherPrefab(other)) => format!(
                "edited: {named} is named for prefab `{other}`, and the others on its link for \
                 `{prefab}`; `unlink {map} {named}` makes it an instance of `{other}` alone"
            ),
            Some(Edit::Scaled) => {
                format!("edited: {named} is scaled or sheared, and no rebuild keeps that; {anew}")
            }
            Some(Edit::PlaceLost) | None => format!(
                "edited: the `_tb_transformation` of {named} no longer says where it stands, so \
                 a rebuild would put it elsewhere, and its pivot and turn are not known; {anew}"
            ),
        }
    }

    /// The command that saves the edit in `copy`: over its own prefab only
    /// where that has not changed since, or the change would be lost.
    fn keeping(&self, copy: &Copy, map: &str, named: &str) -> String {
        if self.names_present(copy) {
            format!("`extract {map} {named} --overwrite` saves the edit to the prefab")
        } else {
            format!(
                "The prefab has changed since, or the name gives no version, so `extract {map} \
                 {named} --name <new name> --pivot <x,y,z>` keeps the edit as a prefab of its own"
            )
        }
    }
}

impl Edit {
    /// Whether this holds back the whole link, whatever flag is given.
    pub(crate) fn holds_back(&self) -> bool {
        match self {
            Self::Content { .. } | Self::Renamed(_) => false,
            Self::OtherPrefab(_) | Self::Scaled | Self::PlaceLost => true,
        }
    }
}
