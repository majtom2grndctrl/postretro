//! What a pair of objects reports. Reports come from the pair, not from the
//! step that paired it: keys changed, moved, reshaped, faces retextured,
//! owner changed, group or layer changed, renamed, link changed, and
//! readdressed when the pair reports nothing else but prints another
//! descriptor.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::DVec3;

use super::content;
use super::links;
use super::lock::{Alignment, locked_by_moves, same_in_place};
use super::pair::Pairs;
use super::textures::{TextureSizes, common};
use crate::map::index::{Index, number};
use crate::map::protected::{self, PROTECTED};
use crate::map::view::{Bounds, Container, ObjectId, Owner};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeyChange {
    pub(crate) key: String,
    pub(crate) old: Option<String>,
    pub(crate) new: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Report {
    Keys(Vec<KeyChange>),
    /// Old and new geometric form.
    Moved {
        from: String,
        to: String,
    },
    Reshaped {
        from: Bounds,
        to: Bounds,
    },
    /// The new file's faces whose texture or alignment changed.
    FacesRetextured(Vec<ObjectId>),
    /// Old and new owner descriptor.
    Owner {
        from: String,
        to: String,
    },
    /// Old and new group or layer descriptor.
    Container {
        from: String,
        to: String,
    },
    Renamed {
        from: String,
        to: String,
    },
    /// Old and new link id of a group that now shares its id with other
    /// groups than before, and how many others shared each.
    Link {
        from: Option<String>,
        to: Option<String>,
        followed: usize,
        follows: usize,
    },
    Readdressed,
    /// An added brush an edit cut from another, or an object it copied: the
    /// source's descriptor as read. Edit reports only; `diff` pairs by data and never splits.
    Source(String),
}

/// One object that differs: a pair with reports, or one side alone.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) old: Option<ObjectId>,
    pub(crate) new: Option<ObjectId>,
    pub(crate) reports: Vec<Report>,
}

/// Where each side's texture sizes come from.
pub(crate) struct Sizes<'s> {
    pub(crate) old: &'s TextureSizes,
    pub(crate) new: &'s TextureSizes,
}

/// `text` without its `~N` tie suffixes.
fn untied(text: &str) -> String {
    let mut out = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '~' && characters.peek().is_some_and(char::is_ascii_digit) {
            while characters.peek().is_some_and(char::is_ascii_digit) {
                characters.next();
            }
        } else {
            out.push(character);
        }
    }
    out
}

fn container_text(index: &Index<'_>, container: Container) -> String {
    index
        .descriptor(match container {
            Container::Group(group) => ObjectId::Group(group),
            Container::Layer(layer) => ObjectId::Layer(layer),
        })
        .to_string()
}

/// Keys changed between two versions of one entity. A point entity's
/// `origin` is its place and reports as moved; a brush entity's place is its
/// brushes, so its `origin` is data like any other key. Of TrenchBroom's own
/// keys only the list of protected ones counts, in any order: it decides
/// what a linked copy keeps.
fn key_changes(
    a: &crate::map::document::Entity,
    b: &crate::map::document::Entity,
    place_is_origin: bool,
) -> Vec<KeyChange> {
    let protects = |entity| {
        let mut keys = protected::keys(entity);
        keys.sort_unstable();
        keys
    };
    let protects_others = protects(a) != protects(b);
    let counts = |key: &str| match key {
        PROTECTED => protects_others,
        "origin" => !place_is_origin,
        _ => !key.starts_with("_tb_"),
    };
    let mut changes = Vec::new();
    for (key, value) in &a.properties {
        if counts(key) && b.property(key) != Some(value.as_str()) {
            changes.push(KeyChange {
                key: key.clone(),
                old: Some(value.clone()),
                new: b.property(key).map(str::to_string),
            });
        }
    }
    for (key, value) in &b.properties {
        if counts(key) && a.property(key).is_none() {
            changes.push(KeyChange {
                key: key.clone(),
                old: None,
                new: Some(value.clone()),
            });
        }
    }
    changes
}

fn is_zero(offset: DVec3) -> bool {
    number::point(offset) == "0,0,0"
}

/// Everything that differs between two versions of a map. With `ties`, a
/// pair whose descriptor changed only in its `~N` suffix reports as
/// readdressed too: an edit's report names every address it shifted.
pub(crate) fn diff(
    a: &Index<'_>,
    b: &Index<'_>,
    pairs: &Pairs,
    sizes: &Sizes<'_>,
    ties: bool,
) -> Vec<Entry> {
    let mut entries = Vec::new();
    let differs = |old: &str, new: &str| {
        if ties {
            old != new
        } else {
            untied(old) != untied(new)
        }
    };
    let mut pair = |old: ObjectId, new: ObjectId, mut reports: Vec<Report>| {
        if reports.is_empty() && differs(a.descriptor(old), b.descriptor(new)) {
            reports.push(Report::Readdressed);
        }
        if !reports.is_empty() {
            entries.push(Entry {
                old: Some(old),
                new: Some(new),
                reports,
            });
        }
    };

    if pairs.worldspawn
        && let (Some(old), Some(new)) = (a.view.worldspawn_entity(), b.view.worldspawn_entity())
    {
        let keys = key_changes(old, new, false);
        let reports = if keys.is_empty() {
            Vec::new()
        } else {
            vec![Report::Keys(keys)]
        };
        pair(ObjectId::Worldspawn, ObjectId::Worldspawn, reports);
    }
    for (x, y) in pairs
        .layers
        .forward
        .iter()
        .enumerate()
        .filter_map(|(x, y)| y.map(|y| (x, y)))
    {
        let mut reports = Vec::new();
        let (from, to) = (&a.view.layers[x].name, &b.view.layers[y].name);
        if from != to {
            reports.push(Report::Renamed {
                from: from.clone(),
                to: to.clone(),
            });
        }
        pair(ObjectId::Layer(x), ObjectId::Layer(y), reports);
    }
    let mut relinked = links::changed(&a.view, &b.view, &pairs.groups);
    for (x, y) in pairs
        .groups
        .forward
        .iter()
        .enumerate()
        .filter_map(|(x, y)| y.map(|y| (x, y)))
    {
        let mut reports = Vec::new();
        let (old, new) = (&a.view.groups[x], &b.view.groups[y]);
        if old.name != new.name {
            reports.push(Report::Renamed {
                from: old.name.clone(),
                to: new.name.clone(),
            });
        }
        if !pairs.containers_pair(old.parent, new.parent) {
            reports.push(Report::Container {
                from: container_text(a, old.parent),
                to: container_text(b, new.parent),
            });
        }
        reports.extend(relinked.remove(&x));
        pair(ObjectId::Group(x), ObjectId::Group(y), reports);
    }
    for (x, y) in pairs
        .entities
        .forward
        .iter()
        .enumerate()
        .filter_map(|(x, y)| y.map(|y| (x, y)))
    {
        pair(
            ObjectId::Entity(x),
            ObjectId::Entity(y),
            entity_reports(a, b, x, y, pairs),
        );
    }
    for (x, y) in pairs
        .brushes
        .forward
        .iter()
        .enumerate()
        .filter_map(|(x, y)| y.map(|y| (x, y)))
    {
        pair(
            ObjectId::Brush(x),
            ObjectId::Brush(y),
            brush_reports(a, b, x, y, pairs, sizes),
        );
    }

    let alone = |matches: &[Option<usize>], wrap: fn(usize) -> ObjectId| -> Vec<ObjectId> {
        matches
            .iter()
            .enumerate()
            .filter(|(_, other)| other.is_none())
            .map(|(at, _)| wrap(at))
            .collect()
    };
    // Worldspawn pairs with itself, so it is alone only when one file
    // lacks it.
    let worldspawn_alone = |held: &Index<'_>| {
        (!pairs.worldspawn && held.view.worldspawn.is_some()).then_some(ObjectId::Worldspawn)
    };
    let removed: Vec<ObjectId> = [
        worldspawn_alone(a).into_iter().collect(),
        alone(&pairs.layers.forward, ObjectId::Layer),
        alone(&pairs.groups.forward, ObjectId::Group),
        alone(&pairs.entities.forward, ObjectId::Entity),
        alone(&pairs.brushes.forward, ObjectId::Brush),
    ]
    .concat();
    let added: Vec<ObjectId> = [
        worldspawn_alone(b).into_iter().collect(),
        alone(&pairs.layers.back, ObjectId::Layer),
        alone(&pairs.groups.back, ObjectId::Group),
        alone(&pairs.entities.back, ObjectId::Entity),
        alone(&pairs.brushes.back, ObjectId::Brush),
    ]
    .concat();
    entries.sort_by_key(|entry| entry.old.map(|old| a.file_order(old)));
    let mut removed: Vec<Entry> = removed
        .into_iter()
        .map(|old| Entry {
            old: Some(old),
            new: None,
            reports: Vec::new(),
        })
        .collect();
    removed.sort_by_key(|entry| entry.old.map(|old| a.file_order(old)));
    let mut added: Vec<Entry> = added
        .into_iter()
        .map(|new| Entry {
            old: None,
            new: Some(new),
            reports: Vec::new(),
        })
        .collect();
    added.sort_by_key(|entry| entry.new.map(|new| b.file_order(new)));
    entries.extend(removed);
    entries.extend(added);
    entries
}

fn entity_reports(a: &Index<'_>, b: &Index<'_>, x: usize, y: usize, pairs: &Pairs) -> Vec<Report> {
    let mut reports = Vec::new();
    let (old, new) = (&a.view.entities[x], &b.view.entities[y]);
    let keys = key_changes(a.view.entity(x), b.view.entity(y), !old.is_brush_entity());
    if !keys.is_empty() {
        reports.push(Report::Keys(keys));
    }
    let (old_class, new_class) = (a.view.entity(x).classname(), b.view.entity(y).classname());
    match (old.origin, new.origin) {
        (Some(from), Some(to)) => {
            if number::point(from) != number::point(to) {
                reports.push(Report::Moved {
                    from: format!("{old_class}@{}", number::point(from)),
                    to: format!("{new_class}@{}", number::point(to)),
                });
            }
        }
        _ => {
            // Moved only when every brush is its old self carried by one
            // translation; bounds that keep their size can hide a resize.
            if number::bounds(&old.bounds) != number::bounds(&new.bounds) {
                if content::entity_planes(a, x) == content::entity_planes(b, y) {
                    reports.push(Report::Moved {
                        from: format!("{old_class}[{}]", number::bounds(&old.bounds)),
                        to: format!("{new_class}[{}]", number::bounds(&new.bounds)),
                    });
                } else {
                    reports.push(Report::Reshaped {
                        from: old.bounds,
                        to: new.bounds,
                    });
                }
            }
        }
    }
    if !pairs.containers_pair(old.container, new.container) {
        reports.push(Report::Container {
            from: container_text(a, old.container),
            to: container_text(b, new.container),
        });
    }
    reports
}

/// A face's centre: its polygon's, or its three points' without a solid.
fn face_centre(index: &Index<'_>, face: usize) -> DVec3 {
    match crate::map::query::bounds_of(index, ObjectId::Face(face)) {
        Some(bounds) => bounds.center(),
        None => DVec3::ZERO,
    }
}

fn brush_reports(
    a: &Index<'_>,
    b: &Index<'_>,
    x: usize,
    y: usize,
    pairs: &Pairs,
    sizes: &Sizes<'_>,
) -> Vec<Report> {
    let mut reports = Vec::new();
    let (old, new) = (&a.view.brushes[x], &b.view.brushes[y]);
    let moved_by = new.bounds.min - old.bounds.min;
    let same_shape =
        content::brush_planes(a, x, old.bounds.min) == content::brush_planes(b, y, new.bounds.min);
    // Faces pair across a move by plane; a reshaped brush's faces pair
    // where their planes did not change.
    let shift = if same_shape { moved_by } else { DVec3::ZERO };
    if same_shape {
        if !is_zero(moved_by) {
            reports.push(Report::Moved {
                from: format!("brush[{}]", number::bounds(&old.bounds)),
                to: format!("brush[{}]", number::bounds(&new.bounds)),
            });
        }
    } else {
        reports.push(Report::Reshaped {
            from: old.bounds,
            to: new.bounds,
        });
    }

    let old_faces = content::brush_faces(a, x);
    let new_faces = content::brush_faces(b, y);
    let mut retextured = Vec::new();
    let mut taken = vec![false; old_faces.len()];
    for (offset, (normal, distance, surface)) in new_faces.iter().enumerate() {
        let key = content::face_plane(*normal, *distance, shift);
        let Some(partner) = (0..old_faces.len()).find(|&at| {
            !taken[at] && content::face_plane(old_faces[at].0, old_faces[at].1, DVec3::ZERO) == key
        }) else {
            continue;
        };
        taken[partner] = true;
        let (old_normal, _, old_surface) = old_faces[partner];
        let changed = if old_surface.texture != surface.texture {
            true
        } else {
            match (
                Alignment::of(old_surface, old_normal),
                Alignment::of(surface, *normal),
            ) {
                (Some(before), Some(after)) if is_zero(shift) => {
                    !same_in_place(&before, &after, old_normal)
                }
                (Some(before), Some(after)) => {
                    let size = common(
                        sizes.old.size(&old_surface.texture),
                        sizes.new.size(&surface.texture),
                    );
                    let centre = face_centre(a, old.faces.start + partner);
                    // A Valve face moved by TrenchBroom, or by `move`, also
                    // turns its rotation field, once per move.
                    !locked_by_moves(&before, &after, shift, centre, size, old_normal)
                }
                _ => content::alignment_text(old_surface) != content::alignment_text(surface),
            }
        };
        if changed {
            retextured.push(ObjectId::Face(new.faces.start + offset));
        }
    }
    if !retextured.is_empty() {
        reports.push(Report::FacesRetextured(retextured));
    }

    let owner_text = |index: &Index<'_>, owner: Owner| match owner {
        Owner::World => "worldspawn".to_string(),
        Owner::Entity(entity) => index.descriptor(ObjectId::Entity(entity)).to_string(),
    };
    let same_owner = match (old.owner, new.owner) {
        (Owner::World, Owner::World) => true,
        (Owner::Entity(from), Owner::Entity(to)) => pairs.entities.forward[from] == Some(to),
        _ => false,
    };
    if !same_owner {
        reports.push(Report::Owner {
            from: owner_text(a, old.owner),
            to: owner_text(b, new.owner),
        });
    }
    // A brush entity reports its own group or layer change; its brushes do
    // not.
    if old.owner == Owner::World
        && new.owner == Owner::World
        && !pairs.containers_pair(old.container, new.container)
    {
        reports.push(Report::Container {
            from: container_text(a, old.container),
            to: container_text(b, new.container),
        });
    }
    reports
}
