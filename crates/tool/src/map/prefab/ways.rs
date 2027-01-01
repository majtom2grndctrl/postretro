//! What a caller is told of an instance that is not current: its state, and
//! the command that mends it, the one that keeps an edit first.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod across;
mod adopt;
mod given;
mod stood;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use glam::DVec3;

use super::content::stands_square;
use super::library::{Library, Unusable};
use super::name::{InstanceName, Stamp};
use super::reasons::Reason;
use super::refused::refused_in;
use super::state::{Copy, Edit, InstanceLink, State};
use super::unprotected::Unprotected;
use super::{Keeps, Side, protected_keys, some_of};
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::index::number;
use crate::map::merge_brushes::linked::Motion;
use crate::map::view::{ObjectId, View};
pub(crate) use across::Across;
pub(crate) use adopt::{Adopt, apart, instance_around, placed};
use given::Given;
use stood::Stood;

/// The map an instance is told of, as the message's reader finds it.
pub(crate) struct Here<'h> {
    index: &'h Index<'h>,
    /// As a command names it.
    pub(crate) file: &'h str,
    library: &'h Library,
    definitions: &'h Rc<Definitions>,
    /// What [`Here::adopt`] found, by prefab: each instance of one asks.
    adopts: RefCell<HashMap<String, Option<Adopt>>>,
}

impl<'h> Here<'h> {
    pub(crate) fn new(
        index: &'h Index<'h>,
        file: &'h str,
        library: &'h Library,
        definitions: &'h Rc<Definitions>,
    ) -> Self {
        Self {
            index,
            file,
            library,
            definitions,
            adopts: RefCell::default(),
        }
    }

    /// What makes the missing file of `prefab`; `None` where no instance of it
    /// in the mod will do.
    fn adopt(&self, prefab: &str) -> Option<Adopt> {
        let mut adopts = self.adopts.borrow_mut();
        let adopt = adopts.entry(prefab.to_string()).or_insert_with(|| {
            Adopt::of(
                self.index,
                self.file,
                self.library,
                self.definitions,
                prefab,
            )
        });
        adopt.clone()
    }

    fn named(&self, group: usize) -> String {
        let named = self.index.shell_descriptor(ObjectId::Group(group));
        named.into_owned()
    }

    /// Whether `group` stands in a group that has copies: what is done to it
    /// is done in each, and nothing can be placed in all of them at once.
    fn in_linked_room(&self, group: usize) -> bool {
        let view = &self.index.view;
        let mut around = view.enclosing_groups(ObjectId::Group(group));
        around.any(|room| {
            let link = view.groups[room].link_id.as_deref();
            let link = link.filter(|link| !link.is_empty());
            let on_it = |held: &&crate::map::view::Group| held.link_id.as_deref() == link;
            link.is_some() && view.groups.iter().filter(on_it).count() > 1
        })
    }
}

impl InstanceLink {
    /// The copies that make the link what it is, by group.
    pub(crate) fn at_fault(&self) -> Vec<usize> {
        let at_fault = self.copies.iter().filter(|copy| copy.state == self.state);
        at_fault.map(|copy| copy.group).collect()
    }

    /// Whether a rebuild may drop what the copies hold and leave each where
    /// it stands.
    pub(crate) fn rebuilds(&self) -> bool {
        let held_back = |copy: &Copy| copy.edit.as_ref().is_some_and(Edit::holds_back);
        !self.copies.iter().any(held_back)
    }

    /// What is wrong with the link and what mends it, for a run over many
    /// maps where `across` is one; `None` for a current link.
    pub(crate) fn says(&self, here: &Here<'_>, across: Option<&Across>) -> Option<String> {
        let prefab = &self.prefab;
        match (&self.present, self.state) {
            (Err(unusable), _) => Some(self.without_prefab(here, across, unusable)),
            (Ok(_), State::Outdated) if self.is_projects(&here.index.view) => Some(format!(
                "outdated: no run of this tool made this instance, and it lacks labels or marks \
                 of prefab `{prefab}`, or holds its own values for what that protects; \
                 `update-prefabs {prefab} {}` gives it those in place and keeps its values",
                shell_word(here.file)
            )),
            (Ok(_), State::Outdated) => Some(format!(
                "outdated: prefab `{prefab}` has changed since this instance was made; \
                 `update-prefabs {prefab} {}` rebuilds it in place and keeps its protected values",
                shell_word(here.file)
            )),
            (Ok(_), State::Edited) => Some(self.edited(here, across)),
            (Ok(_), State::NoUsablePrefab | State::Current) => None,
        }
    }

    /// Whether a project's own hand made the copies that make the link what
    /// it is.
    fn is_projects(&self, view: &View<'_>) -> bool {
        let at_fault = self.at_fault();
        at_fault
            .iter()
            .all(|&group| Keeps::of(view, group) == Keeps::Every)
    }

    /// Whether `extract --overwrite` of `group` would save the edits in it.
    pub(crate) fn saves(&self, group: usize) -> bool {
        self.rebuilds()
            && self
                .copies
                .iter()
                .any(|copy| copy.group == group && self.names_present(copy))
    }

    fn names_present(&self, copy: &Copy) -> bool {
        self.present.as_ref().ok().copied() == copy.stamp.and_then(Stamp::version)
    }

    fn without_prefab(
        &self,
        here: &Here<'_>,
        across: Option<&Across>,
        unusable: &Unusable,
    ) -> String {
        let prefab = &self.prefab;
        let path = here.library.shown(prefab);
        let path_word = shell_word(&path);
        let anew = || {
            let anew = across.and_then(|across| across.anew(self, here));
            anew.unwrap_or_else(|| self.started_anew(here))
        };
        let why = match unusable {
            Unusable::Missing => {
                let adopt = match across {
                    Some(across) => across.adopt(self, here),
                    None => here.adopt(prefab),
                };
                let made = adopt.map(|adopt| self.adopted(here, across, &adopt));
                format!(
                    "there is no file {path}. Get it back from git; failing that, {}",
                    made.unwrap_or_else(anew)
                )
            }
            Unusable::BadName => {
                let name = prefab.clone();
                format!(
                    "{}. No file of that name is read, so {}",
                    Reason::BadName { name },
                    anew()
                )
            }
            Unusable::Unread(why) => format!(
                "{path} does not read as a map: {why}. Get that file back from git; failing that, \
                 only the author can mend it"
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

    /// The way to the file `adopt` makes, and for this instance onto it.
    fn adopted(&self, here: &Here<'_>, across: Option<&Across>, adopt: &Adopt) -> String {
        let map = shell_word(here.file);
        let is_own = |copy: &Copy| adopt.is_from(&map, &here.named(copy.group));
        if self.copies.iter().any(is_own) {
            return adopt.says("makes it from this instance");
        }
        let update = match across {
            Some(across) => across.update(&self.prefab),
            None => format!("update-prefabs {} {map}", self.prefab),
        };
        adopt.says(&format!(
            "makes it from another instance, and `{update}` then brings this one to it"
        ))
    }

    /// The way to a prefab made of this instance, with the others after it.
    fn started_anew(&self, here: &Here<'_>) -> String {
        let mut copies = self.copies.iter();
        match copies.find(|copy| stands_square(&here.index.view, copy.group)) {
            Some(copy) => format!(
                "`extract {} {} --name <new name> --pivot {}` makes a prefab of this instance, \
                 `place` puts that where each other one stands on a quarter turn, with its values \
                 and turn, and `remove` takes the old one away",
                shell_word(here.file),
                here.named(copy.group),
                pivot(&here.index.view, copy.group)
            ),
            None => "only the author can make a prefab of this instance: `extract` takes none off \
                     the quarter turns, so it has to be turned back first, in TrenchBroom"
                .to_string(),
        }
    }

    fn edited(&self, here: &Here<'_>, across: Option<&Across>) -> String {
        // The first that holds its link back, else the first.
        let edited = self.copies.iter().rev().filter(|copy| copy.edit.is_some());
        let Some(copy) = edited.max_by_key(|copy| copy.edit.as_ref().is_some_and(Edit::holds_back))
        else {
            return "edited".to_string();
        };
        let map = shell_word(here.file);
        let named = here.named(copy.group);
        let prefab = &self.prefab;
        let dropping = || match across {
            Some(across) => across.dropping(self),
            None => format!(
                "`update-prefabs {prefab} {map} --overwrite` drops the edit, and that of every \
                 edited instance of `{prefab}` there"
            ),
        };
        match &copy.edit {
            Some(Edit::Content {
                off_axes: doubts_axes,
                no_file: doubts_file,
                look,
            }) => {
                let keep = self.keeping(here, &named);
                let off_axes = " Off the quarter turns a Standard map does not keep every texture \
                                alignment, so this may be no edit at all.";
                let no_file = " A texture in it has no file here, and the comparison goes by a \
                               texture's size, so this may be no edit at all: put the file in \
                               place, then look again.";
                let doubts = [(off_axes, *doubts_axes), (no_file, *doubts_file)];
                let doubts = doubts.iter().filter(|(_, holds)| *holds);
                let doubt: String = doubts.map(|(says, _)| *says).collect();
                let holds = match copy.stamp {
                    Some(Stamp::Project) => {
                        let look = match look.as_slice() {
                            [] => String::new(),
                            look => format!(": {}", named_textures(look)),
                        };
                        format!(
                            "holds what prefab `{prefab}` does not{look}. Its name gives no \
                             version this tool wrote, so nothing says what else it held{}{}",
                            self.unprotected(here, copy.group),
                            self.unplaced(here, copy.group)
                        )
                    }
                    _ => format!(
                        "holds what neither prefab `{prefab}` nor the version in its name does"
                    ),
                };
                format!("edited: {named} {holds}. {keep}; {}.{doubt}", dropping())
            }
            Some(Edit::Renamed(name)) => format!(
                "edited: {named} is named \"{name}\", which names no prefab, and is on a link of \
                 instances of `{prefab}`. `unlink {map} {named}` leaves it a group of its own \
                 under that name; {}, and gives it back the instance's name",
                dropping()
            ),
            Some(Edit::OtherPrefab(other)) => format!(
                "edited: {named} is named for prefab `{other}`, and the others on its link for \
                 `{prefab}`; `unlink {map} {named}` makes it an instance of `{other}` alone"
            ),
            Some(Edit::Scaled) => format!(
                "edited: {named} is scaled or sheared, and no rebuild keeps that; {}",
                self.replaced(here, copy)
            ),
            Some(Edit::PlaceLost(place)) => {
                let bounds = here.index.view.groups[copy.group].bounds;
                let spans = bounds.map_or("holds nothing drawn".to_string(), |bounds| {
                    format!("spans {}", number::bounds(&bounds))
                });
                let lost = match has_place(&here.index.view, copy.group) {
                    true => format!(
                        "the `_tb_transformation` of {named} no longer says where it stands, so a \
                         rebuild would put it elsewhere"
                    ),
                    false => format!(
                        "{named} has no `_tb_transformation`, which puts its pivot at the map's \
                         origin, and it stands elsewhere, so a rebuild would move it"
                    ),
                };
                let options = place.as_ref().and_then(|place| Stood::at(place).options());
                let stands = match options {
                    Some(options) => format!(
                        "what it holds stands where `place` puts the prefab with `{}`",
                        options.trim_start()
                    ),
                    None => "its pivot and turn are not known".to_string(),
                };
                format!(
                    "edited: {lost}. It {spans}; {stands}; {}",
                    self.replaced(here, copy)
                )
            }
            None => "edited".to_string(),
        }
    }

    /// The keys that set the instance `group` of a project apart from the
    /// prefab and are no parameters, and what makes them some.
    fn unprotected(&self, here: &Here<'_>, group: usize) -> String {
        let view = &here.index.view;
        let document = here.library.read(&self.prefab, view.document.newline);
        let (Ok(document), Some(stood)) = (document, Stood::of(view, group)) else {
            return String::new();
        };
        let index = Index::build(&document);
        let prefab = Side::prefab(&index.view);
        let instance = Side::instance(view, group, &stood.motion());
        let mut keys = Unprotected::default();
        let protects = |at| protected_keys(index.view.entity(at));
        keys.add(&prefab, &instance, &protects);
        if keys.is_empty() {
            return String::new();
        }
        format!(
            ". It differs in {}, which the prefab does not protect: if each instance is to have \
             its own, {} make that a parameter, and an update then keeps it",
            keys.listed(&index),
            keys.commands(&index, &here.library.shown(&self.prefab))
        )
    }

    /// Where a rebuild puts a project's instance `group` that has no place of
    /// its own.
    fn unplaced(&self, here: &Here<'_>, group: usize) -> &'static str {
        match has_place(&here.index.view, group) {
            true => "",
            false => {
                ". It has no `_tb_transformation`, so a rebuild puts its pivot at the map's origin"
            }
        }
    }

    /// How to keep what `copy` holds, or put a sound instance in its stead,
    /// where nothing can rebuild it.
    fn replaced(&self, here: &Here<'_>, copy: &Copy) -> String {
        let map = shell_word(here.file);
        let (view, named) = (&here.index.view, here.named(copy.group));
        // Where another copy is sound, parting this one frees the rest.
        let sound = |copy: &Copy| !copy.edit.as_ref().is_some_and(Edit::holds_back);
        let parted = match self.copies.iter().any(sound) {
            true => {
                format!("`unlink {map} {named}` parts it from the others on its link; then ")
            }
            false => String::new(),
        };
        if !stands_square(view, copy.group) {
            return format!(
                "{parted}only the author can replace it, since `extract` and `place` take quarter \
                 turns alone"
            );
        }
        let stood = match &copy.edit {
            Some(Edit::PlaceLost(place)) => place.as_ref().map(Stood::at),
            _ => Stood::of(view, copy.group),
        };
        let kept = format!(
            "{parted}`extract {map} {named} --name <new name> --pivot {}` keeps what it holds",
            pivot_text(stood.as_ref())
        );
        // `remove` in one of the rooms takes it from all, and `place` puts one
        // in none.
        if here.in_linked_room(copy.group) {
            return format!("{kept} in every copy of the group around it");
        }
        let at = match &stood {
            Some(stood) => stood.options(),
            None => Some(" --at <x,y,z>".to_string()),
        };
        let Some(at) = at else {
            return format!(
                "{kept}; only the author can put a mirrored or sheared one in its stead"
            );
        };
        let name = InstanceName::read(&view.groups[copy.group].name);
        let prefab = name.map_or_else(|| self.prefab.clone(), |name| name.prefab);
        let newline = view.document.newline;
        let given = here.library.read(&prefab, newline).map(|document| {
            let still = Motion::shift(DVec3::ZERO);
            let place = stood.as_ref().map_or(still, Stood::motion);
            let prefab = View::of(&document);
            Given::of(here, copy.group, &Side::prefab(&prefab), &place)
        });
        let given = given.unwrap_or_default();
        format!(
            "{kept}, or `place {map} {prefab}{at}{}` puts a sound one there with its values{} and \
             `remove {map} {named}` takes this one away",
            given.words,
            given.left_out()
        )
    }

    /// The command that saves the edit, from an edited copy `extract` takes:
    /// over its own prefab only where that has not changed since, or the
    /// change would be lost. `named` is the copy the message is about.
    fn keeping(&self, here: &Here<'_>, named: &str) -> String {
        let map = shell_word(here.file);
        let view = &here.index.view;
        let copies = self.copies.iter();
        let saved: Vec<&Copy> = copies
            .filter(|copy| matches!(copy.edit, Some(Edit::Content { .. })))
            .filter(|copy| stands_square(view, copy.group))
            .collect();
        let refused = saved.iter().find_map(|copy| {
            let refused = refused_in(here.index, here.file, copy.group);
            (!refused.is_empty()).then_some(refused)
        });
        if let Some(refused) = refused {
            let refused: Vec<String> = refused.into_iter().map(|held| held.message).collect();
            format!(
                "`extract` cannot save the edit as it stands: {}; `check {map}` then names the \
                 command that keeps it",
                refused.join("; ")
            )
        } else if let Some(copy) = saved.iter().find(|copy| self.names_present(copy)) {
            let copy = here.named(copy.group);
            format!("`extract {map} {copy} --overwrite` saves the edit to the prefab")
        } else if let Some(copy) = saved.first() {
            format!(
                "The prefab has changed since, or the name gives no version, so `extract {map} \
                 {} --name <new name> --pivot {}` keeps the edit as a prefab of its own",
                here.named(copy.group),
                pivot(view, copy.group)
            )
        } else {
            format!(
                "Only the author can save the edit: `extract` takes no copy off the quarter \
                 turns, so {named} has to be turned back first, in TrenchBroom"
            )
        }
    }
}

impl Edit {
    /// Whether this holds back the whole link, whatever flag is given.
    pub(crate) fn holds_back(&self) -> bool {
        match self {
            Self::Content { .. } | Self::Renamed(_) => false,
            Self::OtherPrefab(_) | Self::Scaled | Self::PlaceLost(_) => true,
        }
    }
}

/// Whether `group` says where it stands, rightly or not. One that does not
/// stands at the map's origin.
fn has_place(view: &View<'_>, group: usize) -> bool {
    let entity = &view.document.entities[view.groups[group].source];
    entity.property("_tb_transformation").is_some()
}

/// The textures `look`, the first few by name.
fn named_textures(look: &[String]) -> String {
    let each: Vec<String> = look.iter().map(|texture| format!("`{texture}`")).collect();
    let s = if look.len() == 1 { "" } else { "s" };
    format!("the texture{s} {}", some_of(&each))
}

/// Where `group` has its pivot, for the reader to fill in where it is lost.
fn pivot(view: &View<'_>, group: usize) -> String {
    pivot_text(Stood::of(view, group).as_ref())
}

fn pivot_text(stood: Option<&Stood>) -> String {
    stood.map_or("<x,y,z>".to_string(), Stood::pivot_text)
}
