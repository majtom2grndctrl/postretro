//! The prefab file a group becomes: a new one, or the prefab as it was with
//! the group's contents in place of its own.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;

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
use crate::map::view::{ObjectId, Owner, View};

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

        let mut run = Transaction::new(read);
        empty(&mut run, theirs.contents.nodes())?;
        let own =
            |run: &mut Transaction<'_>, id: NodeId, source: &Entity, kept: Option<&Entity>| {
                self.own(run, id, source, kept, new)
            };
        let goes = Goes {
            motion: self.frame.inverse(),
            ids: &ids,
            kept: &kept,
            home: &|brush| homes.get(&brush).copied().unwrap_or(world),
            around: &|kept| Some((LAYER_KEY, parse_id(kept?.property(LAYER_KEY)?)?)),
            after: run.doc.entities.len() - 1,
            rank: &|source| read.entity_position(kept.entities.get(&source)?.id),
            own: &own,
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
        Ok(Saved { finished, groups })
    }

    /// The ids of each group: those its counterpart in the prefab holds, else
    /// the group's own, but for a `_tb_id` another holds in the file and for a
    /// link id that would tie two of the instance's groups again.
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
        let link_of = |group: usize| {
            let link = self.view.groups[group].link_id.clone();
            link.filter(|link| !link.is_empty())
        };
        let kept: HashMap<usize, usize> = pairs.groups.iter().map(|(&a, &b)| (b, a)).collect();
        let entities = &old.document.entities;
        let named = entities.iter().filter_map(|entity| entity.property(ID_KEY));
        let mut taken: Vec<u64> = named.filter_map(parse_id).collect();
        for gone in (0..old.groups.len()).filter(|group| !kept.contains_key(group)) {
            taken.retain(|&id| id != old.groups[gone].id);
        }
        let mut ids = HashMap::new();
        for group in contents.groups() {
            let counterpart = pairs.groups.get(&group).map(|&held| &old.groups[held]);
            let id = match counterpart {
                Some(held) => held.id,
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
            let alone = counterpart
                .and_then(|held| held.link_id.clone())
                .filter(|link| {
                    let holds =
                        |held: &&crate::map::view::Group| held.link_id.as_ref() == Some(link);
                    !link.is_empty() && old.groups.iter().filter(holds).count() == 1
                });
            let linked = link_of(group).filter(|link| {
                let others = contents.groups().filter(|&other| other != group);
                others
                    .into_iter()
                    .any(|other| link_of(other).as_ref() == Some(link))
            });
            let id_of_link = linked.or(alone).or_else(|| link_of(group));
            ids.insert(group, (id, id_of_link.unwrap_or_else(&mut *link)));
        }
        Ok(ids)
    }

    /// The keys entity `id` protects, and the prefab's own value for each.
    fn own(
        &self,
        run: &mut Transaction<'_>,
        id: NodeId,
        source: &Entity,
        kept: Option<&Entity>,
        new: bool,
    ) -> Result<(), String> {
        let position = self.view.document.entity_position(source.id);
        let keys = position.and_then(|position| self.protected.get(&position));
        let keys = keys.map(Vec::as_slice).unwrap_or_default();
        if protected::keys(source) != keys {
            let list = protected::written(keys);
            give(run, id, PROTECTED, (!keys.is_empty()).then_some(&list))?;
        }
        if new {
            return Ok(());
        }
        // One given its label since is the entity it was.
        let held = kept.filter(|kept| {
            let label = kept
                .property(LABEL)
                .filter(|label| !label.trim().is_empty());
            label.is_none() || label == source.property(LABEL)
        });
        for key in keys {
            give(run, id, key, held.and_then(|held| held.property(key)))?;
        }
        Ok(())
    }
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
