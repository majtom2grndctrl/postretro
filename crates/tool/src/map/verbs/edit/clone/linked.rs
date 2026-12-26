//! `clone --linked`: which groups can take copies that share their link id,
//! and what a copy made without the flag says about it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::super::Session;
use super::super::rigid::Work;
use crate::map::blocked::Blocked;
use crate::map::view::ObjectId;

/// Refuse what `--linked` cannot copy: anything but a whole group, a group
/// inside a linked instance, and one holding a group whose link would then
/// nest, since each copy shares the link ids inside it too.
pub(super) fn refuse(session: &mut Session<'_>, work: &[Work]) {
    let mut problems = Vec::new();
    for held in work.iter().filter(|held| held.copy.is_none()) {
        let object = session.describe(held.object);
        let ObjectId::Group(group) = held.object else {
            problems.push(format!(
                "--linked copies whole groups, and {object} is not one; leave the flag out, or \
                 put it in a group first"
            ));
            continue;
        };
        if let Some(around) = instance_around(session, group) {
            let around = session.describe(ObjectId::Group(around));
            problems.push(Blocked::LinkedCopyInside { object, around }.to_string());
        } else if !session.links.is_instance(group) {
            nesting(session, group, &object, &mut problems);
        }
    }
    session.problems.append(&mut problems);
}

/// A problem for each link id a group inside `group` holds that another
/// group holds too: once in every copy and nowhere else, it would follow the
/// copies' own link.
fn nesting(session: &Session<'_>, group: usize, object: &str, problems: &mut Vec<String>) {
    let view = &session.index.view;
    let inside = |other: usize| session.index.contains(group, ObjectId::Group(other));
    let mut met: Vec<&str> = Vec::new();
    for inner in (0..view.groups.len()).filter(|&other| inside(other)) {
        let Some(id) = view.groups[inner].link_id.as_deref() else {
            continue;
        };
        let holders: Vec<usize> = (0..view.groups.len())
            .filter(|&other| view.groups[other].link_id.as_deref() == Some(id))
            .collect();
        if holders.len() < 2 || met.contains(&id) {
            continue;
        }
        met.push(id);
        let held: Vec<String> = holders
            .into_iter()
            .filter(|&holder| inside(holder))
            .map(|holder| session.describe(ObjectId::Group(holder)))
            .collect();
        let blocked = Blocked::LinkedCopyNests {
            object: object.to_string(),
            link: id.to_string(),
            inner: held.join(" "),
        };
        problems.push(blocked.to_string());
    }
}

/// Say of each group alone on its link that its copies do not follow it. A
/// copy of a linked instance follows its link, and one of a group inside an
/// instance follows its own copies in the others.
pub(super) fn note_unlinked(session: &mut Session<'_>, work: &[Work]) {
    for held in work.iter().filter(|held| held.copy.is_none()) {
        let ObjectId::Group(group) = held.object else {
            continue;
        };
        if session.links.is_instance(group) || instance_around(session, group).is_some() {
            continue;
        }
        let named = session.describe(held.object);
        session.notes.notes.push(format!(
            "{named} and its copies are not linked: an edit in one leaves the others as they \
             are. --linked makes copies that follow each other"
        ));
    }
}

/// The innermost linked instance around `group`.
fn instance_around(session: &Session<'_>, group: usize) -> Option<usize> {
    let view = &session.index.view;
    view.enclosing_groups(ObjectId::Group(group))
        .find(|&around| session.links.is_instance(around))
}
