//! Every object's descriptor, and the lookup from a descriptor back to the
//! objects it selects. Built in memory for each map a run reads or an edit
//! leaves; a node keeps its own readings (`view/reading.rs`).
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod descriptor;
mod forms;
pub(crate) mod number;
#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

use super::document::Document;
pub(crate) use super::meta::NAME_KEY;
use super::meta::{Meta, REGION_CLASS};
use super::select::bound::Bound;
use super::view::{Container, ObjectId, View};
use descriptor::{Address, GroupBase, GroupPath, prints_as_identity, prints_as_step, shell_word};
use forms::{Forms, Holders, first_unique_forms};

pub(crate) const LABEL_KEY: &str = "label";

/// A word that names several groups or regions where it needs one: exit
/// status 1, listing them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ambiguous {
    pub(crate) several: Several,
    pub(crate) objects: Vec<ObjectId>,
}

/// What an ambiguous word names several of.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Several {
    /// A path step or `/` scope.
    Groups,
    /// `in:` with this value.
    Regions(String),
}

impl Ambiguous {
    pub(crate) fn groups(groups: Vec<usize>) -> Self {
        Self {
            several: Several::Groups,
            objects: groups.into_iter().map(ObjectId::Group).collect(),
        }
    }
}

pub(crate) struct Index<'d> {
    pub(crate) view: View<'d>,
    /// What a recipe's `@name` holds; `None` where no recipe runs, and the
    /// grammar reads no such word.
    pub(crate) bound: Option<&'d Bound>,
    /// Stands for a map not read yet: a selection's words are read for their
    /// form alone, and one some map could print is no fault.
    pub(crate) unread: bool,
    pub(crate) meta: Meta,
    entity_text: Vec<Cow<'d, str>>,
    group_text: Vec<String>,
    layer_text: Vec<String>,
    brush_text: Vec<Cow<'d, str>>,
    /// Per brush, its faces' texts, worked out when one is asked for.
    face_text: Vec<OnceCell<Box<[String]>>>,
    /// Per region, `region:<name>`, tied when an entity's geometric form
    /// spells it; used only by regions several entities form.
    region_text: Vec<String>,
    /// Geometric form, `~N` aside → objects holding it, file order.
    shapes: HashMap<Cow<'d, str>, Holders>,
    /// Entity indices by non-empty `label`, file order.
    labels: HashMap<&'d str, Vec<usize>>,
    /// By non-empty `name`, `map_region` aside.
    names: HashMap<&'d str, Vec<usize>>,
    group_ids: HashMap<u64, usize>,
    layer_ids: HashMap<u64, usize>,
}

/// A value under `key` that counts as present.
fn nonempty(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}

impl<'d> Index<'d> {
    pub(crate) fn build(document: &'d Document) -> Self {
        let view = View::of(document);
        let meta = Meta::of(&view);
        let mut shapes: HashMap<Cow<'d, str>, Holders> =
            HashMap::with_capacity(view.entities.len() + view.brushes.len());
        let mut hold = |text: Cow<'d, str>, object: ObjectId| match shapes.entry(text) {
            Entry::Vacant(entry) => {
                entry.insert(Holders::One(object));
            }
            Entry::Occupied(mut entry) => entry.get_mut().push(object),
        };
        let mut labels: HashMap<&'d str, Vec<usize>> = HashMap::new();
        let mut names: HashMap<&'d str, Vec<usize>> = HashMap::new();
        let mut regions: HashMap<&'d str, Vec<usize>> = HashMap::new();

        let entity_shape: Vec<&'d str> = (0..view.entities.len())
            .map(|index| view.entity(index).reading().text.as_str())
            .collect();
        let group_shape: Vec<String> = view
            .groups
            .iter()
            .map(|group| match &group.bounds {
                Some(bounds) => format!("group[{}]", number::bounds(bounds)),
                None => "group[]".to_string(),
            })
            .collect();
        let brush_shape: Vec<&'d str> = (0..view.brushes.len())
            .map(|index| view.brush_reading(index).text.as_str())
            .collect();
        for (index, &text) in entity_shape.iter().enumerate() {
            hold(Cow::Borrowed(text), ObjectId::Entity(index));
            let entity = view.entity(index);
            if let Some(label) = nonempty(entity.property(LABEL_KEY)) {
                labels.entry(label).or_default().push(index);
            }
            if let Some(name) = nonempty(entity.property(NAME_KEY)) {
                let names = if entity.classname() == REGION_CLASS {
                    &mut regions
                } else {
                    &mut names
                };
                names.entry(name).or_default().push(index);
            }
        }
        for (index, text) in group_shape.iter().enumerate() {
            hold(Cow::Owned(text.clone()), ObjectId::Group(index));
        }
        for (index, &text) in brush_shape.iter().enumerate() {
            hold(Cow::Borrowed(text), ObjectId::Brush(index));
        }
        // A region several entities form has no other form to fall back
        // to, so when an entity's geometric form spells the same text (a
        // classname starting `region:`), the two tie like shared shapes.
        let region_shape: Vec<String> = meta
            .regions
            .iter()
            .map(|region| format!("region:{}", region.name.as_deref().unwrap_or_default()))
            .collect();
        // A name ending in `~N` could spell a tied entity form, so such a
        // region also joins the tie of the shape before its suffix.
        let mut region_key: Vec<Option<String>> = vec![None; meta.regions.len()];
        for (index, region) in meta.regions.iter().enumerate() {
            if region.object != ObjectId::Region(index) {
                continue;
            }
            let text = &region_shape[index];
            let key = [Some(text.as_str()), strip_tie(text)]
                .into_iter()
                .flatten()
                .find(|key| shapes.contains_key(*key))
                .map(str::to_string);
            if let Some(key) = key {
                shapes
                    .get_mut(key.as_str())
                    .expect("the key was just found")
                    .push(ObjectId::Region(index));
                region_key[index] = Some(key);
            }
        }
        // The place of each object among those that share its shape.
        let ties: HashMap<ObjectId, usize> = shapes
            .values()
            .filter_map(|holders| match holders {
                Holders::One(_) => None,
                Holders::Several(objects) => Some(objects),
            })
            .flat_map(|objects| objects.iter().copied().zip(1..))
            .collect();
        let tied = |text: &'d str, object: ObjectId| -> Cow<'d, str> {
            match ties.get(&object) {
                None => Cow::Borrowed(text),
                Some(tie) => Cow::Owned(format!("{text}~{tie}")),
            }
        };
        let tied_owned = |text: &str, object: ObjectId| match ties.get(&object) {
            None => text.to_string(),
            Some(tie) => format!("{text}~{tie}"),
        };

        let group_ids = view
            .groups
            .iter()
            .enumerate()
            .map(|(index, group)| (group.id, index))
            .collect();
        let layer_ids = view
            .layers
            .iter()
            .enumerate()
            .filter_map(|(index, layer)| layer.id.map(|id| (id, index)))
            .collect();

        let group_text: Vec<String> = (0..view.groups.len())
            .map(|index| {
                group_path_text(&view, index)
                    .unwrap_or_else(|| tied_owned(&group_shape[index], ObjectId::Group(index)))
            })
            .collect();
        let layer_text = view
            .layers
            .iter()
            .map(|layer| match layer.id {
                Some(id) => format!("layer#{id}"),
                None => "layer#default".to_string(),
            })
            .collect();

        let region_text: Vec<String> = region_shape
            .iter()
            .enumerate()
            .map(|(index, text)| match &region_key[index] {
                Some(key) => tied_owned(key, ObjectId::Region(index)),
                None => text.clone(),
            })
            .collect();
        let printed_regions: Vec<&str> = meta
            .region_objects()
            .filter_map(|object| match object {
                ObjectId::Region(index) => Some(region_text[index].as_str()),
                _ => None,
            })
            .collect();

        // Each entity's forms in print order: label, then `region:` or
        // `name:`, then the geometric form, which is unique.
        let entity_forms: Vec<Forms<'d>> = (0..view.entities.len())
            .map(|index| {
                let entity = view.entity(index);
                let shape = tied(entity_shape[index], ObjectId::Entity(index));
                if [LABEL_KEY, NAME_KEY]
                    .iter()
                    .all(|key| entity.property(key).is_none())
                {
                    return Forms::only(shape);
                }
                // The innermost linked instance holding it, when that group
                // prints as an address a scope can use.
                let scope = view
                    .enclosing_groups(ObjectId::Entity(index))
                    .find(|&group| view.groups[group].linked)
                    .filter(|&group| !group_text[group].starts_with("group["));
                let held_in = |holders: &[usize], group: usize| {
                    holders
                        .iter()
                        .filter(|&&holder| {
                            view.enclosing_groups(ObjectId::Entity(holder))
                                .any(|enclosing| enclosing == group)
                        })
                        .count()
                };
                let identity = |prefix: &str,
                                value: Option<&str>,
                                table: &HashMap<&'d str, Vec<usize>>,
                                scoped: bool|
                 -> Option<String> {
                    let value = nonempty(value).filter(|value| prints_as_identity(value))?;
                    let holders = &table[value];
                    if holders.len() == 1 {
                        return Some(format!("{prefix}:{value}"));
                    }
                    let group = scope.filter(|_| scoped)?;
                    (held_in(holders, group) == 1)
                        .then(|| format!("{}/{prefix}:{value}", group_text[group]))
                };
                let name = if entity.classname() == REGION_CLASS {
                    identity("region", entity.property(NAME_KEY), &regions, false)
                } else {
                    identity("name", entity.property(NAME_KEY), &names, true)
                };
                let label = identity("label", entity.property(LABEL_KEY), &labels, true);
                Forms {
                    identities: label.into_iter().chain(name).collect(),
                    shape,
                }
            })
            .collect();
        let entity_text = first_unique_forms(entity_forms, &printed_regions);

        let brush_text: Vec<Cow<'d, str>> = (0..view.brushes.len())
            .map(|index| tied(brush_shape[index], ObjectId::Brush(index)))
            .collect();
        let face_text = vec![OnceCell::new(); view.brushes.len()];

        Self {
            view,
            bound: None,
            unread: false,
            meta,
            entity_text,
            group_text,
            layer_text,
            brush_text,
            face_text,
            region_text,
            shapes,
            labels,
            names,
            group_ids,
            layer_ids,
        }
    }

    /// What [`Index::printed`] finds, `None` when no object prints `text`
    /// nor, on a map not read yet, could.
    pub(crate) fn prints(&self, text: &str) -> Option<Vec<ObjectId>> {
        let objects = self.printed(text);
        (!objects.is_empty() || self.unread && descriptor::may_be_printed(text)).then_some(objects)
    }

    /// The object that prints exactly `text` as its descriptor, or none: no
    /// two objects print the same text. A word found here selects it
    /// before the grammar reads it, so a classname the grammar cannot
    /// parse, or a brush entity of class `group`, still selects itself. A
    /// scan rather than a table: a selection holds a few words, while a
    /// table would copy every descriptor on every run. Of the faces, only a
    /// brush whose own text starts `text` has one that can print it.
    pub(crate) fn printed(&self, text: &str) -> Vec<ObjectId> {
        let view = &self.view;
        let faces = (0..view.brushes.len())
            .filter(|&brush| {
                text.strip_prefix(&*self.brush_text[brush])
                    .is_some_and(|rest| rest.starts_with(':'))
            })
            .flat_map(|brush| view.brushes[brush].faces.clone())
            .map(ObjectId::Face);
        view.whole_objects()
            .chain(faces)
            .chain(self.meta.region_objects())
            .filter(|&object| self.descriptor(object) == text)
            .collect()
    }

    /// The texts of brush `brush`'s faces, one per line.
    fn face_texts(&self, brush: usize) -> &[String] {
        self.face_text[brush].get_or_init(|| {
            let normals = self.view.brush_reading(brush).normals();
            let place = |line: usize| {
                let twins = |lines: &[String]| {
                    let normal = &normals[line];
                    lines.iter().filter(|&other| other == normal).count()
                };
                (twins(normals) > 1).then(|| twins(&normals[..=line]))
            };
            let text = &self.brush_text[brush];
            normals
                .iter()
                .enumerate()
                .map(|(line, normal)| match place(line) {
                    None => format!("{text}:{normal}"),
                    Some(place) => format!("{text}:{normal}~{place}"),
                })
                .collect()
        })
    }

    /// The object's descriptor, as `--json` prints it.
    pub(crate) fn descriptor(&self, object: ObjectId) -> &str {
        match object {
            ObjectId::Worldspawn => "worldspawn",
            ObjectId::Entity(index) => &self.entity_text[index],
            ObjectId::Group(index) => &self.group_text[index],
            ObjectId::Layer(index) => &self.layer_text[index],
            ObjectId::Brush(index) => &self.brush_text[index],
            ObjectId::Face(index) => {
                let face = &self.view.faces[index];
                &self.face_texts(face.brush)[face.line]
            }
            ObjectId::Region(index) => &self.region_text[index],
        }
    }

    /// Every object, in kind order and file order within a kind; regions
    /// several entities form come last.
    pub(crate) fn objects(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.view.objects().chain(self.meta.region_objects())
    }

    /// The object's descriptor as text output prints it: one shell word.
    pub(crate) fn shell_descriptor(&self, object: ObjectId) -> Cow<'_, str> {
        shell_word(self.descriptor(object))
    }

    /// The texture name a face line carries.
    pub(crate) fn face_texture(&self, face: usize) -> &'d str {
        let face = &self.view.faces[face];
        let (entity, brush) = self.view.brushes[face.brush].source;
        &self.view.document.entities[entity].brushes[brush].faces[face.line]
            .surface
            .texture
    }

    /// A face's outward normal as its descriptor prints it, `+z` say.
    pub(crate) fn face_normal(&self, face: usize) -> &str {
        let face = &self.view.faces[face];
        &self.view.brush_reading(face.brush).normals()[face.line]
    }

    /// Where an object comes in the file: an entity, group or layer at its
    /// entity, a brush after its entity's keys, a face at its line. The
    /// default layer sorts with worldspawn, a region several entities form
    /// with its first entity.
    pub(crate) fn file_order(&self, object: ObjectId) -> (usize, usize, usize) {
        let view = &self.view;
        let world = view.worldspawn.unwrap_or(0);
        match object {
            ObjectId::Worldspawn => (world, 0, 0),
            ObjectId::Layer(0) => (world, 0, 1),
            ObjectId::Layer(layer) => (view.layers[layer].source.unwrap_or(world), 0, 0),
            ObjectId::Entity(entity) => (view.entities[entity].source, 0, 0),
            ObjectId::Group(group) => (view.groups[group].source, 0, 0),
            ObjectId::Region(region) => {
                let first = self.meta.regions[region].entities[0];
                (view.entities[first].source, 0, 1)
            }
            ObjectId::Brush(brush) => {
                let (entity, number) = view.brushes[brush].source;
                (entity, number + 1, 0)
            }
            ObjectId::Face(face) => {
                let face = &view.faces[face];
                let (entity, number) = view.brushes[face.brush].source;
                (entity, number + 1, face.line + 1)
            }
        }
    }

    /// The layer an object sits in at any depth; `None` for worldspawn, a
    /// layer, and a region several entities form.
    pub(crate) fn layer_of(&self, object: ObjectId) -> Option<usize> {
        let groups = &self.view.groups;
        let mut cursor = self.view.container_of(object)?;
        // Parents are acyclic by construction; the bound is a guard.
        for _ in 0..=groups.len() {
            match cursor {
                Container::Layer(layer) => return Some(layer),
                Container::Group(group) => cursor = groups[group].parent,
            }
        }
        None
    }

    /// Whether `object` sits inside `group`, at any depth.
    pub(crate) fn contains(&self, group: usize, object: ObjectId) -> bool {
        self.view
            .enclosing_groups(object)
            .any(|enclosing| enclosing == group)
    }

    /// The objects `address` selects, file order within a kind.
    pub(crate) fn resolve(&self, address: &Address) -> Result<Vec<ObjectId>, Ambiguous> {
        let entities = |table: &HashMap<&'d str, Vec<usize>>, key: &str| {
            table
                .get(key)
                .map(|holders| {
                    holders
                        .iter()
                        .map(|&index| ObjectId::Entity(index))
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(match address {
            Address::Worldspawn => self
                .view
                .worldspawn
                .map(|_| ObjectId::Worldspawn)
                .into_iter()
                .collect(),
            Address::Label(label) => entities(&self.labels, label),
            Address::Name(name) => entities(&self.names, name),
            Address::Region(name) => self
                .meta
                .region_named(name)
                .map(|region| self.meta.regions[region].object)
                .into_iter()
                .collect(),
            // `group[…]` is a geometric form a brush entity of class `group`
            // prints too; its `~N` counts both, as printing does.
            Address::Group(GroupPath {
                base: GroupBase::Shape { text, tie },
                steps,
            }) if steps.is_empty() => pick(self.holding(text), *tie),
            Address::Group(path) => self
                .resolve_group(path)?
                .into_iter()
                .map(ObjectId::Group)
                .collect(),
            Address::LayerId(id) => self
                .layer_ids
                .get(id)
                .map(|&index| ObjectId::Layer(index))
                .into_iter()
                .collect(),
            Address::DefaultLayer => vec![ObjectId::Layer(0)],
            Address::Shape { text, tie } => pick(self.holding(text), *tie),
            Address::Face { brush, normal, tie } => {
                let mut faces = Vec::new();
                for object in self.resolve(brush)? {
                    let ObjectId::Brush(brush) = object else {
                        continue;
                    };
                    faces.extend(
                        self.view.brushes[brush]
                            .faces
                            .clone()
                            .filter(|&face| self.face_normal(face) == normal)
                            .map(ObjectId::Face),
                    );
                }
                pick(faces, *tie)
            }
            Address::Scoped { scope, inner } => {
                let groups = self.resolve_group(scope)?;
                let group = match groups.as_slice() {
                    [] => return Ok(Vec::new()),
                    [one] => *one,
                    _ => return Err(Ambiguous::groups(groups)),
                };
                self.resolve(inner)?
                    .into_iter()
                    .filter(|&object| self.contains(group, object))
                    .collect()
            }
        })
    }

    /// The objects whose geometric form, `~N` aside, is `text`.
    fn holding(&self, text: &str) -> Vec<ObjectId> {
        self.shapes
            .get(text)
            .map_or_else(Vec::new, |holders| holders.as_slice().to_vec())
    }

    /// The groups a group descriptor and its path steps select.
    pub(crate) fn resolve_group(&self, path: &GroupPath) -> Result<Vec<usize>, Ambiguous> {
        let mut current: Vec<usize> = match &path.base {
            GroupBase::Id(id) => self.group_ids.get(id).copied().into_iter().collect(),
            // `~N` counts every holder of the shape, as printing does, and
            // then names a group or nothing.
            GroupBase::Shape { text, tie } => pick(self.holding(text), *tie)
                .into_iter()
                .filter_map(|object| match object {
                    ObjectId::Group(index) => Some(index),
                    _ => None,
                })
                .collect(),
        };
        for step in &path.steps {
            let parent = match current.as_slice() {
                [] => return Ok(Vec::new()),
                [one] => *one,
                _ => return Err(Ambiguous::groups(current)),
            };
            current = self.view.groups[parent]
                .children
                .iter()
                .copied()
                .filter(|&child| &self.view.groups[child].name == step)
                .collect();
            if current.len() > 1 {
                return Err(Ambiguous::groups(current));
            }
        }
        Ok(current)
    }
}

/// The `~N`th of `objects`, or all of them without a tie.
fn pick(objects: Vec<ObjectId>, tie: Option<usize>) -> Vec<ObjectId> {
    match tie {
        None => objects,
        Some(tie) => objects.get(tie - 1).copied().into_iter().collect(),
    }
}

/// `group#<outer id>/<name>/…` for a group inside a linked instance, when
/// every step prints and is the only group of its name in its parent.
fn group_path_text(view: &View<'_>, index: usize) -> Option<String> {
    let group = &view.groups[index];
    let Some(root) = group.linked_root else {
        return Some(format!("group#{}", group.id));
    };
    let mut steps = Vec::new();
    let mut cursor = index;
    while cursor != root {
        let step = &view.groups[cursor];
        let super::view::Container::Group(parent) = step.parent else {
            return None;
        };
        let siblings = view.groups[parent]
            .children
            .iter()
            .filter(|&&sibling| view.groups[sibling].name == step.name)
            .count();
        if !prints_as_step(&step.name) || siblings != 1 {
            return None;
        }
        steps.push(step.name.as_str());
        cursor = parent;
    }
    steps.reverse();
    Some(format!(
        "group#{}/{}",
        view.groups[root].id,
        steps.join("/")
    ))
}

/// `text` without a trailing `~N` tie suffix, when it has one.
fn strip_tie(text: &str) -> Option<&str> {
    let (base, number) = text.rsplit_once('~')?;
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(base)
}
