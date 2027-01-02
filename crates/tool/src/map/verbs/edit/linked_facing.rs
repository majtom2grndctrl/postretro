//! The facing a rigid verb leaves an entity. One that goes as a linked copy
//! takes its leader's turned facing carried into its frame, not a turn of
//! its own, unless an instance protects the key.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashSet;

use super::Session;
use super::linked_keys::{Differed, in_frame, protected_keys, same};
use super::rigid::{Lead, Part};
use crate::map::document::{Entity, NodeId};
use crate::map::edit::facing;
use crate::map::view::{ObjectId, View};

/// The facing a motion leaves one entity.
#[derive(Default)]
pub(super) struct Facing {
    /// Each facing key that changes, and its value; `None` drops it.
    keys: Vec<(String, Option<String>)>,
    /// The unprotected ones a copy held otherwise than its leader.
    differing: Vec<Differing>,
}

/// One facing key a copy, `copy`, held otherwise than its leader's carried.
pub(super) struct Differing {
    node: NodeId,
    copy: ObjectId,
    leader: ObjectId,
    key: String,
    held: Option<String>,
    had: Option<String>,
}

/// What `part`'s motion leaves of its entity's facing. `chosen` is what the
/// user selected and no group carries. A copy's comes from its leader as
/// read, so it does not hang on which of the two lands first.
pub(super) fn of(
    session: &Session<'_>,
    part: &Part,
    chosen: &HashSet<ObjectId>,
) -> Result<Facing, String> {
    let definitions = &session.opening.definitions;
    let own = || {
        let run = &session.run;
        run.turned_facing(part.id, &part.motion, definitions)
    };
    let lead = part.copy.filter(|_| !part.motion.is_shift());
    let Some((lead, (copy, leader))) = lead.zip(lead.and_then(|lead| pair(session, part, &lead)))
    else {
        let keys = own()?.map(|(key, value)| (key, Some(value)));
        return Ok(Facing {
            keys: keys.into_iter().collect(),
            ..Facing::default()
        });
    };
    let document = session.index.view.document;
    let (copy, source) = (&document.entities[copy], &document.entities[leader]);
    let class = &definitions.of_entity(source);
    let Ok(led) = facing::turned(class, &source.properties, lead.motion.rotation) else {
        // The leader's own turn refuses the run.
        return Ok(Facing::default());
    };
    let protected = protected_keys(members(session, leader));
    let mut result = source.properties.clone();
    if let Some((key, value)) = &led {
        match result.iter_mut().find(|(held, _)| held == key) {
            Some((_, held)) => held.clone_from(value),
            None => result.push((key.clone(), value.clone())),
        }
    }
    let mut facing = Facing::default();
    let own = own();
    if is_chosen(session, chosen, part.object) {
        let turns_own = |key: &str| protected.iter().any(|held| held == key);
        match &own {
            Ok(Some((key, value))) if turns_own(key) => {
                facing.keys.push((key.clone(), Some(value.clone())));
            }
            Err(reason) if protected.iter().any(|key| facing::is_facing_key(key)) => {
                return Err(reason.clone());
            }
            _ => {}
        }
    }
    // The key TrenchBroom turns on either. Where one turns, or the copy's own
    // cannot, any the copy alone holds goes too: it would face it elsewhere.
    let turned = |key: &str| {
        let turns = |facing: Option<&(String, String)>| facing.is_some_and(|(held, _)| held == key);
        turns(led.as_ref()) || own.as_ref().is_ok_and(|own| turns(own.as_ref()))
    };
    let alone = |key: &str| copy.property(key).is_some() && source.property(key).is_none();
    let turns = led.is_some() || !matches!(own, Ok(None));
    // An `angle` TrenchBroom gave one of the two alone stays with that one.
    let held_by = |entity: &Entity, key: &str| entity.property(key).is_some();
    let apart =
        |key: &str| facing::means_nothing(class, key) && held_by(copy, key) != held_by(source, key);
    if let Ok(Some((key, value))) = &own
        && apart(key)
        && !protected.contains(key)
    {
        facing.keys.push((key.clone(), Some(value.clone())));
    }
    let turning = facing::FACING_KEYS
        .into_iter()
        .filter(|key| !apart(key) && (turned(key) || (turns && alone(key))))
        .filter(|key| !protected.iter().any(|held| held == key));
    for key in turning {
        let wanted = in_frame(class, &result, key, lead.frame.rotation)?;
        let had = in_frame(class, &source.properties, key, lead.frame.rotation)?;
        let held = copy.property(key);
        if !same(key, held, had.as_deref()) {
            facing.differing.push(Differing {
                node: part.id,
                copy: part.object,
                leader: session.object_of(leader).expect("a member's leader"),
                key: key.to_string(),
                held: held.map(str::to_string),
                had,
            });
        }
        facing.keys.push((key.to_string(), wanted));
    }
    Ok(facing)
}

/// Write `facing` on entity `id`. Returns the keys to note once every motion
/// has landed.
pub(super) fn write(
    session: &mut Session<'_>,
    id: NodeId,
    facing: Facing,
) -> Result<Vec<Differing>, String> {
    for (key, value) in facing.keys {
        match value {
            Some(value) => session.run.set_key(id, &key, &value)?,
            None => session.run.unset_key(id, &key)?,
        };
    }
    Ok(facing.differing)
}

/// Note each of `differing`, with the value the whole run leaves the copy.
pub(super) fn note(session: &mut Session<'_>, differing: &[Differing]) {
    for one in differing {
        let entity = session.run.entity(one.node);
        let note = Differed {
            copy: &session.describe(one.copy),
            source: &session.describe(one.leader),
            key: &one.key,
            held: one.held.as_deref(),
            had: one.had.as_deref(),
            now: entity.and_then(|entity| entity.property(&one.key)),
        }
        .note();
        session.notes.notes.push(note);
    }
}

/// The document entity `part` is as read, and the one it follows: the same
/// member of the instance its leader stands in.
fn pair(session: &Session<'_>, part: &Part, lead: &Lead) -> Option<(usize, usize)> {
    let view = &session.index.view;
    let copy = source(view, part.object)?;
    let place = session.links.place(copy)?;
    let leading = session.links.place(source(view, lead.object)?)?;
    let instances = &session.links.links[place.link].instances;
    let leader = instances[leading.instance].members[place.position];
    Some((copy, leader))
}

/// Entity `entity`, a member of a linked instance, in every instance.
fn members<'s>(session: &'s Session<'_>, entity: usize) -> impl Iterator<Item = &'s Entity> {
    let document = session.index.view.document;
    let place = session.links.place(entity);
    place.into_iter().flat_map(move |place| {
        let instances = &session.links.links[place.link].instances;
        instances
            .iter()
            .map(move |instance| &document.entities[instance.members[place.position]])
    })
}

/// The document entity that holds or is `object`.
fn source(view: &View<'_>, object: ObjectId) -> Option<usize> {
    match object {
        ObjectId::Entity(entity) => Some(view.entities[entity].source),
        ObjectId::Group(group) => Some(view.groups[group].source),
        ObjectId::Brush(brush) => Some(view.brushes[brush].source.0),
        _ => None,
    }
}

/// Whether the user chose member `object`: it, all its brushes, or a group
/// around it inside its instance. The instance itself, chosen, goes as a
/// whole and chooses no member.
fn is_chosen(session: &Session<'_>, chosen: &HashSet<ObjectId>, object: ObjectId) -> bool {
    let view = &session.index.view;
    let by_brush = || match object {
        ObjectId::Entity(entity) => {
            let mut brushes = view.entities[entity].brushes.clone();
            !brushes.is_empty() && brushes.all(|brush| chosen.contains(&ObjectId::Brush(brush)))
        }
        _ => false,
    };
    chosen.contains(&object)
        || view
            .enclosing_groups(object)
            .take_while(|&group| !session.links.is_instance(group))
            .any(|group| chosen.contains(&ObjectId::Group(group)))
        || by_brush()
}
