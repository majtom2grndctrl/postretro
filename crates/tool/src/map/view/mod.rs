//! A map read as its author sees it in TrenchBroom: entities, brushes,
//! faces, groups and layers as objects, each brush with the solid it draws.
//! Read verbs work on this; nothing here writes.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod containers;

use std::collections::HashSet;
use std::ops::Range;

use glam::DVec3;

use super::document::{Document, Entity, NodeId};
use super::geometry::{Hull, Plane};
use containers::{
    ContainerTable, DEFAULT_LAYER_NAME, GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY, TB_NAME_KEY,
    Warning, container_kind, parse_id,
};

pub(crate) const WORLDSPAWN: &str = "worldspawn";

/// One object a read verb can name. Indices are into the [`View`]'s lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum ObjectId {
    Worldspawn,
    Entity(usize),
    Group(usize),
    Layer(usize),
    Brush(usize),
    Face(usize),
    /// A region several `map_region` entities form by sharing a name;
    /// indexes `meta::Meta::regions`. A lone `map_region` is its own region
    /// and stays an [`ObjectId::Entity`].
    Region(usize),
}

/// An axis-aligned box. `min <= max` on every axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bounds {
    pub(crate) min: DVec3,
    pub(crate) max: DVec3,
}

impl Bounds {
    pub(crate) fn point(at: DVec3) -> Self {
        Self { min: at, max: at }
    }

    pub(crate) fn of_points(mut points: impl Iterator<Item = DVec3>) -> Option<Self> {
        let first = points.next()?;
        Some(points.fold(Self::point(first), |bounds, point| bounds.with(point)))
    }

    pub(crate) fn with(self, point: DVec3) -> Self {
        Self {
            min: self.min.min(point),
            max: self.max.max(point),
        }
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub(crate) fn center(&self) -> DVec3 {
        (self.min + self.max) / 2.0
    }
}

/// Where an object sits in TrenchBroom's tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Container {
    Group(usize),
    /// `0` is the default layer.
    Layer(usize),
}

pub(crate) const DEFAULT_LAYER: Container = Container::Layer(0);

/// What the brushes of an entity belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    /// Worldspawn, a group or a layer: TrenchBroom draws them as one world.
    World,
    Entity(usize),
}

#[derive(Debug)]
pub(crate) struct EntityView {
    /// Document entity index.
    pub(crate) source: usize,
    pub(crate) container: Container,
    pub(crate) brushes: Range<usize>,
    /// A point entity's `origin`, `0 0 0` when absent; `None` for a brush
    /// entity.
    pub(crate) origin: Option<DVec3>,
    pub(crate) bounds: Bounds,
}

impl EntityView {
    pub(crate) fn is_brush_entity(&self) -> bool {
        self.origin.is_none()
    }
}

#[derive(Debug)]
pub(crate) struct BrushView {
    /// Document entity index, and the brush's index within that entity.
    pub(crate) source: (usize, usize),
    pub(crate) owner: Owner,
    /// For a brush entity's brush, the entity's container.
    pub(crate) container: Container,
    pub(crate) faces: Range<usize>,
    pub(crate) hull: Option<Hull>,
    /// The hull's bounds; without a hull, the bounds of its face points.
    pub(crate) bounds: Bounds,
}

#[derive(Debug)]
pub(crate) struct FaceView {
    pub(crate) brush: usize,
    /// Index among the document brush's face lines.
    pub(crate) line: usize,
    /// `None` when the line's three points are collinear.
    pub(crate) plane: Option<Plane>,
}

impl FaceView {
    /// The outward unit normal, zero for a face with no plane.
    pub(crate) fn normal(&self) -> DVec3 {
        self.plane.map_or(DVec3::ZERO, |plane| plane.normal)
    }
}

#[derive(Debug)]
pub(crate) struct Group {
    /// Document entity index.
    pub(crate) source: usize,
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) link_id: Option<String>,
    pub(crate) parent: Container,
    /// Another group shares its link id.
    pub(crate) linked: bool,
    /// The outermost linked instance enclosing it, itself excluded.
    pub(crate) linked_root: Option<usize>,
    /// The groups directly inside it, file order.
    pub(crate) children: Vec<usize>,
    /// Its members' bounds, at any depth; `None` when it holds nothing.
    pub(crate) bounds: Option<Bounds>,
}

#[derive(Debug)]
pub(crate) struct Layer {
    /// Document entity index; `None` for the default layer.
    pub(crate) source: Option<usize>,
    pub(crate) id: Option<u64>,
    pub(crate) name: String,
}

pub(crate) struct View<'d> {
    pub(crate) document: &'d Document,
    /// Document entity index of worldspawn.
    pub(crate) worldspawn: Option<usize>,
    pub(crate) entities: Vec<EntityView>,
    pub(crate) brushes: Vec<BrushView>,
    pub(crate) faces: Vec<FaceView>,
    pub(crate) groups: Vec<Group>,
    /// `layers[0]` is the default layer.
    pub(crate) layers: Vec<Layer>,
    pub(crate) warnings: Vec<Warning>,
}

/// What a document entity is to the view.
#[derive(Clone, Copy)]
enum Role {
    Worldspawn,
    Entity(usize),
    Group(usize),
    Layer(usize),
    /// A group or layer TrenchBroom drops: neither object nor container.
    Dropped,
}

impl<'d> View<'d> {
    pub(crate) fn of(document: &'d Document) -> Self {
        let table = ContainerTable::of(document);
        let mut roles = vec![Role::Dropped; document.entities.len()];
        let worldspawn = document
            .entities
            .iter()
            .position(|entity| entity.classname() == WORLDSPAWN);
        if let Some(index) = worldspawn {
            roles[index] = Role::Worldspawn;
        }
        for (group, &source) in table.groups.iter().enumerate() {
            roles[source] = Role::Group(group);
        }
        let mut layers = vec![Layer {
            source: None,
            id: None,
            name: DEFAULT_LAYER_NAME.to_string(),
        }];
        for &source in &table.layers {
            roles[source] = Role::Layer(layers.len());
            let entity = &document.entities[source];
            layers.push(Layer {
                source: Some(source),
                id: entity.property(ID_KEY).and_then(parse_id),
                name: entity.property(TB_NAME_KEY).unwrap_or_default().to_string(),
            });
        }
        let mut entity_count = 0;
        for (index, entity) in document.entities.iter().enumerate() {
            if Some(index) != worldspawn && container_kind(entity).is_none() {
                roles[index] = Role::Entity(entity_count);
                entity_count += 1;
            }
        }

        // A member names its group, else its layer; one the file lacks or
        // TrenchBroom drops leaves it in the default layer.
        let parent_of = |entity: &Entity| -> Container {
            if let Some(group) = entity
                .property(GROUP_KEY)
                .and_then(|t| table.group_named(t))
                && let Role::Group(group) = roles[group]
            {
                return Container::Group(group);
            }
            if let Some(layer) = entity
                .property(LAYER_KEY)
                .and_then(|t| table.layer_named(t))
                && let Role::Layer(layer) = roles[layer]
            {
                return Container::Layer(layer);
            }
            DEFAULT_LAYER
        };

        let mut groups: Vec<Group> = Vec::with_capacity(table.groups.len());
        for &source in &table.groups {
            let entity = &document.entities[source];
            groups.push(Group {
                source,
                id: entity
                    .property(ID_KEY)
                    .and_then(parse_id)
                    .expect("a kept group has an id"),
                name: entity.property(TB_NAME_KEY).unwrap_or_default().to_string(),
                link_id: entity
                    .property(LINK_KEY)
                    .filter(|id| !id.is_empty())
                    .map(str::to_string),
                parent: DEFAULT_LAYER,
                linked: false,
                linked_root: None,
                children: Vec::new(),
                bounds: None,
            });
        }
        // Parents in file order; a parent that would close a loop is cut,
        // leaving that group in the default layer.
        for index in 0..groups.len() {
            let parent = parent_of(&document.entities[groups[index].source]);
            let mut cursor = parent;
            let mut loops = false;
            while let Container::Group(above) = cursor {
                if above == index {
                    loops = true;
                    break;
                }
                cursor = groups[above].parent;
            }
            groups[index].parent = if loops { DEFAULT_LAYER } else { parent };
        }
        for index in 0..groups.len() {
            if let Container::Group(parent) = groups[index].parent {
                groups[parent].children.push(index);
            }
        }
        let mut link_counts = std::collections::HashMap::<&str, usize>::new();
        for group in &groups {
            if let Some(link) = &group.link_id {
                *link_counts.entry(link.as_str()).or_default() += 1;
            }
        }
        let linked: Vec<bool> = groups
            .iter()
            .map(|group| {
                group
                    .link_id
                    .as_deref()
                    .is_some_and(|link| link_counts[link] > 1)
            })
            .collect();
        for index in 0..groups.len() {
            groups[index].linked = linked[index];
            let mut root = None;
            let mut cursor = groups[index].parent;
            while let Container::Group(above) = cursor {
                if linked[above] {
                    root = Some(above);
                }
                cursor = groups[above].parent;
            }
            groups[index].linked_root = root;
        }

        let mut entities = Vec::with_capacity(entity_count);
        let mut brushes = Vec::with_capacity(document.brush_count());
        let mut faces = Vec::new();
        for (index, entity) in document.entities.iter().enumerate() {
            let (owner, container) = match roles[index] {
                Role::Worldspawn | Role::Dropped => (Owner::World, DEFAULT_LAYER),
                Role::Group(group) => (Owner::World, Container::Group(group)),
                Role::Layer(layer) => (Owner::World, Container::Layer(layer)),
                Role::Entity(view) => (Owner::Entity(view), parent_of(entity)),
            };
            let first = brushes.len();
            for (brush_index, brush) in entity.brushes.iter().enumerate() {
                let face_start = faces.len();
                let planes: Vec<Option<Plane>> = brush
                    .faces
                    .iter()
                    .map(|face| Plane::from_points(&face.points))
                    .collect();
                for (line, plane) in planes.iter().enumerate() {
                    faces.push(FaceView {
                        brush: brushes.len(),
                        line,
                        plane: *plane,
                    });
                }
                let hull = Hull::of(&planes);
                let bounds = match &hull {
                    Some(hull) => Bounds::of_points(hull.vertices()),
                    None => Bounds::of_points(brush.faces.iter().flat_map(|face| face.points)),
                }
                .unwrap_or(Bounds::point(DVec3::ZERO));
                brushes.push(BrushView {
                    source: (index, brush_index),
                    owner,
                    container,
                    faces: face_start..faces.len(),
                    hull,
                    bounds,
                });
            }
            if let Role::Entity(_) = roles[index] {
                let range = first..brushes.len();
                let (origin, bounds) = if range.is_empty() {
                    let origin = parse_origin(entity.property("origin"));
                    (Some(origin), Bounds::point(origin))
                } else {
                    let bounds = brushes[range.clone()]
                        .iter()
                        .map(|brush| brush.bounds)
                        .reduce(Bounds::union)
                        .expect("a brush entity has a brush");
                    (None, bounds)
                };
                entities.push(EntityView {
                    source: index,
                    container,
                    brushes: range,
                    origin,
                    bounds,
                });
            }
        }

        // Members' bounds reach every enclosing group.
        let add = |groups: &mut Vec<Group>, container: Container, bounds: Bounds| {
            let mut cursor = container;
            while let Container::Group(group) = cursor {
                let held = &mut groups[group].bounds;
                *held = Some(held.map_or(bounds, |held| held.union(bounds)));
                cursor = groups[group].parent;
            }
        };
        for entity in &entities {
            add(&mut groups, entity.container, entity.bounds);
        }
        for brush in &brushes {
            if brush.owner == Owner::World {
                add(&mut groups, brush.container, brush.bounds);
            }
        }

        Self {
            document,
            worldspawn,
            entities,
            brushes,
            faces,
            groups,
            layers,
            warnings: table.warnings,
        }
    }

    pub(crate) fn entity(&self, index: usize) -> &'d Entity {
        &self.document.entities[self.entities[index].source]
    }

    pub(crate) fn worldspawn_entity(&self) -> Option<&'d Entity> {
        self.worldspawn.map(|index| &self.document.entities[index])
    }

    /// Every object, in kind order and file order within a kind.
    pub(crate) fn objects(&self) -> impl Iterator<Item = ObjectId> + '_ {
        let worldspawn = self.worldspawn.map(|_| ObjectId::Worldspawn);
        worldspawn
            .into_iter()
            .chain((0..self.entities.len()).map(ObjectId::Entity))
            .chain((0..self.groups.len()).map(ObjectId::Group))
            .chain((0..self.layers.len()).map(ObjectId::Layer))
            .chain((0..self.brushes.len()).map(ObjectId::Brush))
            .chain((0..self.faces.len()).map(ObjectId::Face))
    }

    /// The container an object sits in directly; `None` for worldspawn, a
    /// layer, and a face (which sits in its brush).
    pub(crate) fn container_of(&self, object: ObjectId) -> Option<Container> {
        match object {
            ObjectId::Entity(index) => Some(self.entities[index].container),
            ObjectId::Group(index) => Some(self.groups[index].parent),
            ObjectId::Brush(index) => Some(self.brushes[index].container),
            ObjectId::Face(index) => Some(self.brushes[self.faces[index].brush].container),
            ObjectId::Worldspawn | ObjectId::Layer(_) | ObjectId::Region(_) => None,
        }
    }

    /// The node `object` stands for; `None` for a face, a region and the
    /// default layer, which have none.
    pub(crate) fn node_of(&self, object: ObjectId) -> Option<NodeId> {
        let position = match object {
            ObjectId::Brush(brush) => {
                let (entity, held) = self.brushes[brush].source;
                return Some(self.document.entities[entity].brushes[held].id);
            }
            ObjectId::Worldspawn => self.worldspawn?,
            ObjectId::Entity(entity) => self.entities[entity].source,
            ObjectId::Group(group) => self.groups[group].source,
            ObjectId::Layer(layer) => self.layers[layer].source?,
            ObjectId::Face(_) | ObjectId::Region(_) => return None,
        };
        Some(self.document.entities[position].id)
    }

    /// The brush entity a brush belongs to; `None` for a world brush and for
    /// anything but a brush.
    pub(crate) fn owner_of(&self, object: ObjectId) -> Option<ObjectId> {
        let ObjectId::Brush(brush) = object else {
            return None;
        };
        match self.brushes[brush].owner {
            Owner::Entity(entity) => Some(ObjectId::Entity(entity)),
            _ => None,
        }
    }

    /// The object node `id` is, if it stands in the map.
    pub(crate) fn object_at(&self, id: NodeId) -> Option<ObjectId> {
        let Some(source) = self.document.entity_position(id) else {
            let place = self.document.brush_position(id)?;
            let brush = self.brushes.iter().position(|held| held.source == place)?;
            return Some(ObjectId::Brush(brush));
        };
        if self.worldspawn == Some(source) {
            return Some(ObjectId::Worldspawn);
        }
        let entity = self.entities.iter().position(|held| held.source == source);
        if let Some(entity) = entity {
            return Some(ObjectId::Entity(entity));
        }
        if let Some(group) = self.groups.iter().position(|held| held.source == source) {
            return Some(ObjectId::Group(group));
        }
        let layer = |held: &Layer| held.source == Some(source);
        self.layers.iter().position(layer).map(ObjectId::Layer)
    }

    /// The groups enclosing `object`, innermost first, itself excluded.
    pub(crate) fn enclosing_groups(&self, object: ObjectId) -> impl Iterator<Item = usize> + '_ {
        let mut cursor = self.container_of(object);
        let mut seen = HashSet::new();
        std::iter::from_fn(move || match cursor {
            Some(Container::Group(group)) if seen.insert(group) => {
                cursor = Some(self.groups[group].parent);
                Some(group)
            }
            _ => None,
        })
    }
}

/// An `origin` value; a missing or unreadable component reads as 0.
fn parse_origin(value: Option<&str>) -> DVec3 {
    let mut components = value.unwrap_or_default().split_whitespace().map(|token| {
        token
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
    });
    let mut next = || components.next().unwrap_or(0.0);
    DVec3::new(next(), next(), next())
}
