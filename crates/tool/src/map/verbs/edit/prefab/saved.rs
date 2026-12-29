//! The prefab file a group becomes: a new one, or the prefab as it was with
//! the group's contents in place of its own.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::contents::{self, Contents, Goes, Ids, Kept, empty, give};
use super::pairs::{Pairs, Side};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::{Finished, Transaction};
use crate::map::fgd::Definitions;
use crate::map::merge::linked::Motion;
use crate::map::prefab::LABEL;
use crate::map::protected::{self, PROTECTED};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::containers::{ID_KEY, LAYER_KEY, parse_id};
use crate::map::view::{Group, ObjectId, Owner, View};

/// The group a prefab is made of.
pub(super) struct Made<'m, 'd> {
    /// The map, its lines ending as the prefab's do.
    pub(super) view: &'m View<'d>,
    pub(super) group: usize,
    /// The prefab's frame onto the map.
    pub(super) frame: Motion,
    /// The keys each entity protects in the prefab, by its place in the
    /// document; nothing where it protects none.
    pub(super) protected: &'m HashMap<usize, Vec<String>>,
    pub(super) sizes: &'m TextureSizes,
    pub(super) definitions: &'m Definitions,
}

/// The file made, and which group of the map each of its groups is.
pub(super) struct Saved {
    pub(super) finished: Finished,
    /// By the group's view index in the file.
    pub(super) groups: Vec<usize>,
    /// The entity of the file each of the group's became, by the latter's
    /// place in the map's document.
    pub(super) copies: HashMap<usize, NodeId>,
    /// The parameters the prefab has a value for no more.
    pub(super) lost: Vec<Lost>,
}

/// A value of the prefab's own that no entity of the group surely is the one
/// to keep.
pub(super) struct Lost {
    pub(super) label: String,
    pub(super) key: String,
}

impl Made<'_, '_> {
    /// Put the group's contents in place of those of the prefab `read`, which
    /// keeps its layers, its worldspawn's keys and its own value for each key
    /// it then protects. With `new` the prefab is made here, and takes the
    /// group's values. `link` makes a link id.
    pub(super) fn saved(
        &self,
        read: &Document,
        new: bool,
        link: &mut dyn FnMut() -> String,
    ) -> Result<Saved, String> {
        let old = View::of(read);
        let ours = Side {
            contents: Contents {
                view: self.view,
                group: Some(self.group),
            },
            back: self.frame.inverse(),
        };
        let theirs = Side {
            contents: Contents {
                view: &old,
                group: None,
            },
            back: Motion::shift(DVec3::ZERO),
        };
        let pairs = Pairs::of(&ours, &theirs);
        let kept = pairs.kept(&ours.contents, &theirs.contents);
        let ids = self.ids(&pairs, &old, link)?;
        let world = old
            .worldspawn_entity()
            .ok_or("the prefab has no worldspawn")?
            .id;
        let homes = homes(&kept, &old);
        let lost = match new {
            true => Vec::new(),
            false => self.lost(&pairs, &old),
        };
        let unsure = |at: &usize| self.view.entities[*at].source;
        let unsure: HashSet<usize> = pairs.unsure.iter().map(unsure).collect();

        let mut run = Transaction::new(read);
        empty(&mut run, theirs.contents.nodes())?;
        let copies = RefCell::new(HashMap::new());
        let own_values =
            |run: &mut Transaction<'_>, id: NodeId, source: &Entity, kept: Option<&Entity>| {
                let position = self.view.document.entity_position(source.id);
                copies
                    .borrow_mut()
                    .extend(position.map(|position| (position, id)));
                let keys = position.and_then(|position| self.protected.get(&position));
                let keys = keys.map(Vec::as_slice).unwrap_or_default();
                let sure = position.is_some_and(|position| !unsure.contains(&position));
                own(run, id, source, keys, (!new).then(|| kept.filter(|_| sure)))
            };
        let goes = Goes {
            motion: self.frame.inverse(),
            ids: &ids,
            kept: &kept,
            home: &|brush| homes.get(&brush).copied().unwrap_or(world),
            around: &|kept| Some((LAYER_KEY, parse_id(kept?.property(LAYER_KEY)?)?)),
            after: run.doc.entities.len() - 1,
            rank: &|source| read.entity_position(kept.entities.get(&source)?.id),
            own: &own_values,
            alike: true,
        };
        contents::write(
            &mut run,
            &ours.contents,
            &goes,
            self.sizes,
            self.definitions,
        )?;
        let finished = run.finish()?;
        let by_id: HashMap<u64, usize> = ids.iter().map(|(&group, ids)| (ids.0, group)).collect();
        let view = View::of(&finished.doc);
        let groups = view.groups.iter().map(|group| by_id[&group.id]).collect();
        Ok(Saved {
            finished,
            groups,
            copies: copies.into_inner(),
            lost,
        })
    }

    /// The ids of each group: those its counterpart in the prefab holds, else
    /// the group's own, but for one another holds in the file.
    fn ids(
        &self,
        pairs: &Pairs,
        old: &View<'_>,
        link: &mut dyn FnMut() -> String,
    ) -> Result<HashMap<usize, Ids>, String> {
        let contents = Contents {
            view: self.view,
            group: Some(self.group),
        };
        let kept: HashMap<usize, usize> = pairs.groups.iter().map(|(&a, &b)| (b, a)).collect();
        let entities = &old.document.entities;
        let named = entities.iter().filter_map(|entity| entity.property(ID_KEY));
        let mut taken: Vec<u64> = named.filter_map(parse_id).collect();
        for gone in (0..old.groups.len()).filter(|group| !kept.contains_key(group)) {
            taken.retain(|&id| id != old.groups[gone].id);
        }
        let mut links = self.links(pairs, old, link);
        let mut ids = HashMap::new();
        for group in contents.groups() {
            let id = match pairs.groups.get(&group) {
                Some(&held) => old.groups[held].id,
                None => {
                    let own = self.view.groups[group].id;
                    let id = if taken.contains(&own) {
                        let highest = taken.iter().max().copied().unwrap_or(0);
                        let next = highest.checked_add(1);
                        next.ok_or("the prefab holds the highest _tb_id there is")?
                    } else {
                        own
                    };
                    taken.push(id);
                    id
                }
            };
            let link = links.remove(&group).expect("each group has a link");
            ids.insert(group, (id, link));
        }
        Ok(ids)
    }

    /// The link id of each group. The file ties two only where the map does:
    /// a group alone on its link keeps the one its counterpart is alone on,
    /// and the others keep their own unless that one is given out by then.
    fn links(
        &self,
        pairs: &Pairs,
        old: &View<'_>,
        link: &mut dyn FnMut() -> String,
    ) -> HashMap<usize, String> {
        fn link_of(group: &Group) -> Option<&str> {
            group.link_id.as_deref().filter(|link| !link.is_empty())
        }
        let contents = Contents {
            view: self.view,
            group: Some(self.group),
        };
        let own = |group: usize| link_of(&self.view.groups[group]);
        let tied = |group: usize| {
            let mut others = contents.groups().filter(|&other| other != group);
            own(group).is_some() && others.any(|other| own(other) == own(group))
        };
        let mut links = HashMap::new();
        for group in contents.groups().filter(|&group| !tied(group)) {
            let held = pairs.groups.get(&group);
            let held = held.and_then(|&held| link_of(&old.groups[held]));
            let alone = held.filter(|&held| {
                let on = |other: &&Group| link_of(other) == Some(held);
                old.groups.iter().filter(on).count() == 1
            });
            links.extend(alone.map(|held| (group, held.to_string())));
        }
        let mut given: HashSet<String> = links.values().cloned().collect();
        // By the map's link, the file's.
        let mut ties: HashMap<&str, String> = HashMap::new();
        for group in contents.groups() {
            if links.contains_key(&group) {
                continue;
            }
            let own = own(group);
            let tied = own.and_then(|own| ties.get(own).cloned());
            let id = tied.unwrap_or_else(|| {
                let free = own.filter(|&own| !given.contains(own));
                free.map_or_else(&mut *link, str::to_string)
            });
            ties.extend(own.map(|own| (own, id.clone())));
            given.insert(id.clone());
            links.insert(group, id);
        }
        links
    }

    /// The values `old` gives a parameter whose entity only its class told.
    fn lost(&self, pairs: &Pairs, old: &View<'_>) -> Vec<Lost> {
        let mut unsure: Vec<usize> = pairs.unsure.iter().copied().collect();
        unsure.sort_unstable();
        let mut lost = Vec::new();
        for at in unsure {
            let held = old.entity(pairs.entities[&at]);
            let keys = self.protected.get(&self.view.entities[at].source);
            let label = self.view.entity(at).property(LABEL).unwrap_or_default();
            let keys = keys.into_iter().flatten();
            lost.extend(
                keys.filter(|key| held.property(key).is_some())
                    .map(|key| Lost {
                        label: label.to_string(),
                        key: key.clone(),
                    }),
            );
        }
        lost
    }
}

/// Mark `keys` as those entity `id`, a copy of `source`, protects, and give
/// each the value `held` has: the entity it was in the prefab, where that is
/// told. A new prefab, with no `held`, takes the group's.
fn own(
    run: &mut Transaction<'_>,
    id: NodeId,
    source: &Entity,
    keys: &[String],
    held: Option<Option<&Entity>>,
) -> Result<(), String> {
    if protected::keys(source) != keys {
        let list = protected::written(keys);
        give(run, id, PROTECTED, (!keys.is_empty()).then_some(&list))?;
    }
    let Some(held) = held else {
        return Ok(());
    };
    for key in keys {
        give(run, id, key, held.and_then(|held| held.property(key)))?;
    }
    Ok(())
}

/// By the source's brush, the entity that held the one it takes the place of:
/// a layer of the author's, else worldspawn.
fn homes(kept: &Kept, old: &View<'_>) -> HashMap<NodeId, NodeId> {
    let entities = &old.document.entities;
    let home = |brush: NodeId| {
        let Some(ObjectId::Brush(at)) = old.object_at(brush) else {
            return None;
        };
        let held = &old.brushes[at];
        let loose = Contents {
            view: old,
            group: None,
        }
        .inner(held.container)
        .is_none();
        (held.owner == Owner::World && loose).then(|| entities[held.source.0].id)
    };
    let brushes = kept.brushes.iter();
    brushes
        .filter_map(|(&source, held)| Some((source, home(held.id)?)))
        .collect()
}
