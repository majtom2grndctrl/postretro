//! What `extract` says of the links it cut, the scripts that look a group up,
//! the values it dropped, and where each copy stood and stands.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use super::super::super::Session;
use super::super::instance::links_inside;
use super::super::saved::Lost;
use super::super::taken;
use super::super::twins::cuts;
use super::Plan;
use crate::map::dialect::Dialect;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{Source, is_plain, listed, some_of};
use crate::map::query::diff::content::bounds_text;
use crate::map::view::{ObjectId, View};

impl Plan {
    /// Say which links the run cut, in the map and in the prefab.
    pub(super) fn say_links(&self, session: &mut Session<'_>, read: &View<'_>, source: &Source) {
        let view = &session.index.view;
        let mut notes = Vec::new();
        for cut in cuts(view, &self.twins) {
            let names = cut.places.iter().map(|&place| {
                let group = self.twins[0].groups[place];
                session.describe(ObjectId::Group(group))
            });
            let names: Vec<String> = names.collect();
            let link = &cut.link;
            if cut.outside.is_empty() {
                let kept = match self.over {
                    None => "; the prefab keeps it",
                    Some(_) => "",
                };
                notes.push(format!(
                    "`link:{link}` was cut in the map: it ties {} to each other, and in an \
                     instance each follows only its counterparts in the instance's own copies\
                     {kept}",
                    names.join(" and ")
                ));
            } else {
                notes.push(format!(
                    "`link:{link}` was cut at {}: {} inside it no longer follow{} the groups \
                     outside",
                    session.describe(ObjectId::Group(self.twins[0].group)),
                    names.join(", "),
                    if names.len() == 1 { "s" } else { "" }
                ));
            }
        }
        if self.over.is_some() {
            let now = links_inside(&View::of(&source.document));
            for (link, names) in links_inside(read) {
                if !now.iter().any(|(held, _)| *held == link) {
                    notes.push(format!(
                        "`link:{link}` was cut in the prefab: it tied {} to each other, which no \
                         instance keeps",
                        names.join(" and ")
                    ));
                }
            }
        }
        session.notes.notes.extend(notes);
    }

    /// Name each parameter left with no value of the prefab's, written to
    /// `path`.
    pub(super) fn say_lost(&self, session: &mut Session<'_>, path: &str, lost: &[Lost]) {
        for Lost { label, key } in lost {
            let entity = shell_word(&format!("label:{label}")).into_owned();
            session.notes.warnings.push(format!(
                "warning: {entity} has another label than any entity of prefab `{}` had, and \
                 neither its place nor its keys tell which it was, so the prefab holds no value \
                 of its own for `{key}` there; `set {} {entity} {}` gives it one",
                self.prefab,
                shell_word(path),
                shell_word(&format!("{key}=<value>"))
            ));
        }
    }

    /// Name each value a copy held that none protects: it holds the selected
    /// group's now, as TrenchBroom would leave it.
    pub(super) fn say_overruled(&self, session: &mut Session<'_>) {
        let view = &session.index.view;
        let entities = &view.document.entities;
        let (first, copies) = self.twins.split_first().expect("the group itself");
        let mut notes = Vec::new();
        for copy in copies {
            let mut values = Vec::new();
            for (&own, &held) in first.entities.iter().zip(&copy.entities) {
                let keys = self.protected.get(&own).map_or(&[][..], Vec::as_slice);
                let (own, held) = (&entities[own], &entities[held]);
                let plain = held.properties.iter().filter(|(key, value)| {
                    let differs = own.property(key) != Some(value.as_str());
                    differs && is_plain(key) && !keys.contains(key)
                });
                values.extend(plain.map(|(key, value)| match own.property(key) {
                    Some(now) => format!("`{key}={value}` is `{now}` now"),
                    None => format!("`{key}={value}` is gone"),
                }));
            }
            if !values.is_empty() {
                notes.push(format!(
                    "{} is a linked copy and protected none of these, so it holds what {} does: {}",
                    session.describe(ObjectId::Group(copy.group)),
                    session.describe(ObjectId::Group(first.group)),
                    some_of(&values)
                ));
            }
        }
        session.notes.notes.extend(notes);
    }

    pub(super) fn say_scripts(&self, session: &mut Session<'_>, file: &Path) -> Result<(), String> {
        let view = &session.index.view;
        let was = self
            .twins
            .iter()
            .map(|twin| view.groups[twin.group].name.as_str());
        let was: Vec<&str> = was.collect();
        let warnings = taken::warnings(&session.index, file, &was, &self.prefab)?;
        session.notes.warnings.extend(warnings);
        Ok(())
    }

    /// Say what `place` takes, and where each copy stood and stands.
    pub(super) fn say_copies(&self, session: &mut Session<'_>, file: &Path, source: &Source) {
        let parameters = listed(&View::of(&source.document));
        if !parameters.is_empty() {
            let list = parameters.join(", ");
            let note = format!("`place` takes {list}, each here with the prefab's value");
            session.notes.notes.push(note);
        }
        let before = &session.index.view;
        let after = View::of(&session.run.doc);
        let node = |group: usize| before.document.entities[before.groups[group].source].id;
        let now = self
            .twins
            .iter()
            .filter_map(|twin| match after.object_at(node(twin.group)) {
                Some(ObjectId::Group(now)) => Some((twin.group, now)),
                _ => None,
            });
        let now: Vec<(usize, usize)> = now.collect();
        let groups: Vec<usize> = now.iter().map(|&(_, now)| now).collect();
        let definitions = &session.opening.definitions;
        let dialect = Dialect::of(&session.run.doc).ok();
        let fits = source.as_rebuilt(&after, &groups, file, definitions);
        let mut notes = Vec::new();
        for (&(was, now), fit) in now.iter().zip(fits) {
            let named = session.describe(ObjectId::Group(was));
            if self.over.is_some() {
                let text = |view: &View<'_>, group: usize| {
                    let bounds = view.groups[group].bounds.as_ref();
                    bounds.map_or("nothing".to_string(), bounds_text)
                };
                let (was, now) = (text(before, was), text(&after, now));
                notes.push(match was == now {
                    true => format!("{named} spans {now}, as before"),
                    false => format!("{named} spanned {was} and now spans {now}"),
                });
            }
            notes.extend(fit.notes(&named, dialect, &|node| {
                let object = before.object_at(node);
                object.map_or("one it gained".to_string(), |object| {
                    session.describe(object)
                })
            }));
        }
        session.notes.notes.extend(notes);
    }
}
