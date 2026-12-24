//! Every object's descriptor, and the lookup from a descriptor back to the
//! objects it selects. Built in memory on each run; nothing is cached.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod descriptor;
pub(crate) mod number;
#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::HashMap;

use super::document::Document;
pub(crate) use super::meta::NAME_KEY;
use super::meta::{Meta, REGION_CLASS};
use super::select::bound::Bound;
use super::view::{Container, ObjectId, View};
use descriptor::{Address, GroupBase, GroupPath, prints_as_identity, prints_as_step, shell_word};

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
    pub(crate) meta: Meta,
    entity_text: Vec<String>,
    group_text: Vec<String>,
    layer_text: Vec<String>,
    brush_text: Vec<String>,
    face_text: Vec<String>,
    /// Per region, `region:<name>`, tied when an entity's geometric form
    /// spells it; used only by regions several entities form.
    region_text: Vec<String>,
    /// Canonical normal text per face.
    face_normal: Vec<String>,
    /// Geometric form, `~N` aside → objects holding it, file order.
    shapes: HashMap<String, Vec<ObjectId>>,
    /// Entity indices by non-empty `label`, file order.
    labels: HashMap<String, Vec<usize>>,
    /// By non-empty `name`, `map_region` aside.
    names: HashMap<String, Vec<usize>>,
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
        let mut shapes: HashMap<String, Vec<ObjectId>> = HashMap::new();
        let mut labels: HashMap<String, Vec<usize>> = HashMap::new();
        let mut names: HashMap<String, Vec<usize>> = HashMap::new();
        let mut regions: HashMap<String, Vec<usize>> = HashMap::new();

        let entity_shape: Vec<String> = view
            .entities
            .iter()
            .enumerate()
            .map(|(index, entity)| {
                let class = view.entity(index).classname();
                match entity.origin {
                    Some(origin) => format!("{class}@{}", number::point(origin)),
                    None => format!("{class}[{}]", number::bounds(&entity.bounds)),
                }
            })
            .collect();
        let group_shape: Vec<String> = view
            .groups
            .iter()
            .map(|group| match &group.bounds {
                Some(bounds) => format!("group[{}]", number::bounds(bounds)),
                None => "group[]".to_string(),
            })
            .collect();
        let brush_shape: Vec<String> = view
            .brushes
            .iter()
            .map(|brush| format!("brush[{}]", number::bounds(&brush.bounds)))
            .collect();
        for (index, text) in entity_shape.iter().enumerate() {
            shapes
                .entry(text.clone())
                .or_default()
                .push(ObjectId::Entity(index));
            let entity = view.entity(index);
            if let Some(label) = nonempty(entity.property(LABEL_KEY)) {
                labels.entry(label.to_string()).or_default().push(index);
            }
            if let Some(name) = nonempty(entity.property(NAME_KEY)) {
                let names = if entity.classname() == REGION_CLASS {
                    &mut regions
                } else {
                    &mut names
                };
                names.entry(name.to_string()).or_default().push(index);
            }
        }
        for (index, text) in group_shape.iter().enumerate() {
            shapes
                .entry(text.clone())
                .or_default()
                .push(ObjectId::Group(index));
        }
        for (index, text) in brush_shape.iter().enumerate() {
            shapes
                .entry(text.clone())
                .or_default()
                .push(ObjectId::Brush(index));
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
                    .get_mut(&key)
                    .expect("the key was just found")
                    .push(ObjectId::Region(index));
                region_key[index] = Some(key);
            }
        }
        let tied = |text: &str, object: ObjectId| -> String {
            let Some(holders) = shapes.get(text) else {
                return text.to_string();
            };
            if holders.len() == 1 {
                return text.to_string();
            }
            let place = holders
                .iter()
                .position(|&holder| holder == object)
                .expect("an object holds its own shape");
            format!("{text}~{}", place + 1)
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
                    .unwrap_or_else(|| tied(&group_shape[index], ObjectId::Group(index)))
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
                Some(key) => tied(key, ObjectId::Region(index)),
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
        let entity_forms: Vec<Vec<String>> = (0..view.entities.len())
            .map(|index| {
                let entity = view.entity(index);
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
                                table: &HashMap<String, Vec<usize>>,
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
                identity("label", entity.property(LABEL_KEY), &labels, true)
                    .into_iter()
                    .chain(name)
                    .chain([tied(&entity_shape[index], ObjectId::Entity(index))])
                    .collect()
            })
            .collect();
        let entity_text = first_unique_forms(entity_forms, &printed_regions);

        let brush_text: Vec<String> = (0..view.brushes.len())
            .map(|index| tied(&brush_shape[index], ObjectId::Brush(index)))
            .collect();
        let face_normal: Vec<String> = view
            .faces
            .iter()
            .map(|face| number::normal(face.normal()))
            .collect();
        let mut face_text = Vec::with_capacity(view.faces.len());
        for brush in &view.brushes {
            let range = brush.faces.clone();
            for face in range.clone() {
                let normal = &face_normal[face];
                let base = format!("{}:{normal}", brush_text[view.faces[face].brush]);
                let twins: Vec<usize> = range
                    .clone()
                    .filter(|&other| &face_normal[other] == normal)
                    .collect();
                face_text.push(if twins.len() == 1 {
                    base
                } else {
                    let place = twins.iter().position(|&twin| twin == face).unwrap_or(0);
                    format!("{base}~{}", place + 1)
                });
            }
        }

        Self {
            view,
            bound: None,
            meta,
            entity_text,
            group_text,
            layer_text,
            brush_text,
            face_text,
            region_text,
            face_normal,
            shapes,
            labels,
            names,
            group_ids,
            layer_ids,
        }
    }

    /// The object that prints exactly `text` as its descriptor, or none: no
    /// two objects print the same text. A word found here selects it
    /// before the grammar reads it, so a classname the grammar cannot
    /// parse, or a brush entity of class `group`, still selects itself. A
    /// scan rather than a table: a selection holds a few words, while a
    /// table would copy every descriptor, faces included, on every run.
    pub(crate) fn printed(&self, text: &str) -> Vec<ObjectId> {
        self.objects()
            .filter(|&object| self.descriptor(object) == text)
            .collect()
    }

    /// The object's descriptor, as `--json` prints it.
    pub(crate) fn descriptor(&self, object: ObjectId) -> &str {
        match object {
            ObjectId::Worldspawn => "worldspawn",
            ObjectId::Entity(index) => &self.entity_text[index],
            ObjectId::Group(index) => &self.group_text[index],
            ObjectId::Layer(index) => &self.layer_text[index],
            ObjectId::Brush(index) => &self.brush_text[index],
            ObjectId::Face(index) => &self.face_text[index],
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
        &self.face_normal[face]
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
        let entities = |table: &HashMap<String, Vec<usize>>, key: &str| {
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
            }) if steps.is_empty() => {
                pick(self.shapes.get(text).cloned().unwrap_or_default(), *tie)
            }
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
            Address::Shape { text, tie } => {
                pick(self.shapes.get(text).cloned().unwrap_or_default(), *tie)
            }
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
                            .filter(|&face| &self.face_normal[face] == normal)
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

    /// The groups a group descriptor and its path steps select.
    pub(crate) fn resolve_group(&self, path: &GroupPath) -> Result<Vec<usize>, Ambiguous> {
        let mut current: Vec<usize> = match &path.base {
            GroupBase::Id(id) => self.group_ids.get(id).copied().into_iter().collect(),
            // `~N` counts every holder of the shape, as printing does, and
            // then names a group or nothing.
            GroupBase::Shape { text, tie } => {
                pick(self.shapes.get(text).cloned().unwrap_or_default(), *tie)
                    .into_iter()
                    .filter_map(|object| match object {
                        ObjectId::Group(index) => Some(index),
                        _ => None,
                    })
                    .collect()
            }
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

/// Each entity's printed text: the first of its forms that no other object
/// prints. An identity form (label, `region:` or `name:`, scoped or not)
/// that spells another object's descriptor falls through to the next form;
/// the last, geometric form is unique already. Only entities and regions
/// several entities form can spell an identity form: every other descriptor
/// starts `brush[`, `group[`, `layer#` or `worldspawn`, or is a `group#`
/// path whose steps hold no `:`. A fall-through can print a geometric form
/// another entity's identity spells, so this repeats until nothing falls;
/// each round moves an entity one form on, so it ends.
fn first_unique_forms(forms: Vec<Vec<String>>, regions: &[&str]) -> Vec<String> {
    let mut chosen = vec![0; forms.len()];
    loop {
        let mut printed: HashMap<&str, usize> = HashMap::new();
        let current = forms.iter().zip(&chosen).map(|(own, &at)| own[at].as_str());
        for text in current.chain(regions.iter().copied()) {
            *printed.entry(text).or_default() += 1;
        }
        let falling: Vec<usize> = (0..forms.len())
            .filter(|&entity| {
                let at = chosen[entity];
                at + 1 < forms[entity].len() && printed[forms[entity][at].as_str()] > 1
            })
            .collect();
        if falling.is_empty() {
            break;
        }
        for entity in falling {
            chosen[entity] += 1;
        }
    }
    forms
        .into_iter()
        .zip(chosen)
        .map(|(mut own, at)| own.swap_remove(at))
        .collect()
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
