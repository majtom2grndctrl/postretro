//! Changing a document tree. A removed node passes the text before it to the
//! node that follows, so comments and blank lines around it stay where they
//! were.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashMap;

use super::{Brush, Document, Entity, Face, Node, NodeId, Part};
use crate::map::style;

/// Keys TrenchBroom writes after an entity's own, from its tree: a new key
/// goes before them, where its next save would put it.
const TRAILING_KEYS: &[&str] = &["_tb_group", "_tb_layer", "_tb_protected_properties"];

impl Document {
    /// Take the node ids of `from`, a tree of the same shape, node for node,
    /// and go on numbering where it stopped.
    pub(crate) fn take_ids(&mut self, from: &Self) {
        for (entity, held) in self.entities.iter_mut().zip(&from.entities) {
            entity.id = held.id;
            for (brush, held) in entity.brushes.iter_mut().zip(&held.brushes) {
                brush.id = held.id;
            }
        }
        self.next_id = from.next_id;
    }

    /// The first id no node held yet: one at or past it is new since.
    pub(crate) fn next_id(&self) -> NodeId {
        NodeId(self.next_id)
    }
}

impl Entity {
    /// Remove the brushes `remove` names, by index, keeping the order of the
    /// rest. Each removed brush takes its label and lines with it; the text
    /// before it joins whatever follows.
    pub(crate) fn remove_brushes(&mut self, remove: &[bool]) -> Vec<Brush> {
        let mut carry = String::new();
        let mut new_index = Vec::with_capacity(self.brushes.len());
        let mut kept = 0;
        for &gone in remove {
            new_index.push((!gone).then_some(kept));
            kept += usize::from(!gone);
        }
        let mut brushes = std::mem::take(&mut self.brushes).into_iter();
        let mut order = Vec::with_capacity(self.order.len());
        let mut survivors = Vec::with_capacity(kept);
        let mut removed = Vec::new();
        for part in std::mem::take(&mut self.order) {
            match part {
                Part::Brush(index) => {
                    let mut brush = brushes.next().expect("order names every brush");
                    match new_index[index] {
                        Some(new) => {
                            brush.lead.insert_str(0, &std::mem::take(&mut carry));
                            survivors.push(brush);
                            order.push(Part::Brush(new));
                        }
                        None => {
                            carry.push_str(&std::mem::take(&mut brush.lead));
                            removed.push(brush);
                        }
                    }
                }
                Part::Property(index) => {
                    let node = &mut self.property_text[index];
                    node.lead.insert_str(0, &std::mem::take(&mut carry));
                    order.push(part);
                }
            }
        }
        self.tail.insert_str(0, &carry);
        self.brushes = survivors;
        self.order = order;
        removed
    }

    /// Put `pieces` where brush `held` stands, in order, and return the
    /// brush they replace. The first piece takes the text before it and its
    /// `// brush N` comment, so a file not numbered 0..n keeps every comment
    /// as written; the returned (replaced) brush keeps its face lines.
    pub(crate) fn splice_brush(&mut self, held: usize, mut pieces: Vec<Brush>) -> Brush {
        let count = pieces.len();
        if let Some(first) = pieces.first_mut() {
            first.lead = std::mem::take(&mut self.brushes[held].lead);
            first.label = self.brushes[held].label.take();
        }
        let mut order = Vec::with_capacity(self.order.len() + count);
        for part in std::mem::take(&mut self.order) {
            match part {
                Part::Brush(index) if index == held => {
                    order.extend((held..held + count).map(Part::Brush));
                }
                Part::Brush(index) if index > held => order.push(Part::Brush(index + count - 1)),
                other => order.push(other),
            }
        }
        self.order = order;
        let mut removed = self.brushes.splice(held..=held, pieces);
        let replaced = removed.next().expect("the brush was there");
        drop(removed);
        if count == 0 {
            // No piece takes the text before it: the next node does.
            match self.brushes.get_mut(held) {
                Some(next) => next.lead.insert_str(0, &replaced.lead),
                None => self.tail.insert_str(0, &replaced.lead),
            }
        }
        replaced
    }

    /// Append `brush` after the entity's last brush, printed with no text
    /// before it.
    pub(crate) fn push_brush(&mut self, mut brush: Brush) {
        brush.lead.clear();
        self.order.push(Part::Brush(self.brushes.len()));
        self.brushes.push(brush);
    }
}

impl Entity {
    /// Set `key` to `value`. An existing key changes in place; a new one goes
    /// after the entity's other keys, before those TrenchBroom writes from
    /// its tree. Returns the old value.
    pub(crate) fn set_property(&mut self, key: &str, value: &str) -> Option<String> {
        if let Some(index) = self.properties.iter().position(|(name, _)| name == key) {
            if self.properties[index].1 == value {
                return Some(value.to_string());
            }
            let old = std::mem::replace(&mut self.properties[index].1, value.to_string());
            self.property_text[index].text = None;
            return Some(old);
        }
        // Before the first of the trailing tree keys, if the keys end in a
        // run of them; otherwise after the last key. `properties` stays in
        // file order.
        let mut at = self
            .order
            .iter()
            .rposition(|part| matches!(part, Part::Property(_)))
            .map_or(0, |last| last + 1);
        while at > 0
            && let Part::Property(before) = self.order[at - 1]
            && TRAILING_KEYS.contains(&self.properties[before].0.as_str())
        {
            at -= 1;
        }
        let index = self.order[..at]
            .iter()
            .filter(|part| matches!(part, Part::Property(_)))
            .count();
        for part in &mut self.order {
            if let Part::Property(other) = part
                && *other >= index
            {
                *other += 1;
            }
        }
        self.properties
            .insert(index, (key.to_string(), value.to_string()));
        self.property_text.insert(
            index,
            Node {
                lead: String::new(),
                text: None,
            },
        );
        self.order.insert(at, Part::Property(index));
        None
    }

    /// Remove `key`; the text before its line joins what follows. Returns
    /// the old value.
    pub(crate) fn remove_property(&mut self, key: &str) -> Option<String> {
        let index = self.properties.iter().position(|(name, _)| name == key)?;
        let (_, old) = self.properties.remove(index);
        let node = self.property_text.remove(index);
        let at = self
            .order
            .iter()
            .position(|part| *part == Part::Property(index))
            .expect("order names every key");
        self.order.remove(at);
        match self.order.get(at) {
            Some(Part::Property(next)) => {
                // Indices above the removed one shift down below.
                let next = if *next > index { next - 1 } else { *next };
                self.property_text[next].lead.insert_str(0, &node.lead);
            }
            Some(Part::Brush(next)) => self.brushes[*next].lead.insert_str(0, &node.lead),
            None => self.tail.insert_str(0, &node.lead),
        }
        for part in &mut self.order {
            if let Part::Property(other) = part
                && *other > index
            {
                *other -= 1;
            }
        }
        Some(old)
    }
}

impl Document {
    /// An id no node of this document holds.
    pub(crate) fn fresh_id(&mut self) -> NodeId {
        self.next_id += 1;
        NodeId(self.next_id - 1)
    }

    /// The position of the entity `id`.
    pub(crate) fn entity_position(&self, id: NodeId) -> Option<usize> {
        self.entities.iter().position(|entity| entity.id == id)
    }

    /// The entity and brush positions of the brush `id`.
    pub(crate) fn brush_position(&self, id: NodeId) -> Option<(usize, usize)> {
        self.entities.iter().enumerate().find_map(|(entity, held)| {
            held.brushes
                .iter()
                .position(|brush| brush.id == id)
                .map(|brush| (entity, brush))
        })
    }

    /// A new brush holding `faces`, unlabelled; renumbering labels it
    /// where the file numbers its brushes.
    pub(crate) fn new_brush(&mut self, faces: Vec<Face>) -> Brush {
        let newline = self.newline;
        Brush {
            id: self.fresh_id(),
            label: None,
            faces,
            lead: String::new(),
            open: format!("{{{newline}"),
            tail: String::new(),
            close: format!("}}{newline}"),
        }
    }

    /// A new entity with `properties`, no brushes and nothing printed yet.
    pub(crate) fn new_entity(&mut self, properties: Vec<(String, String)>) -> Entity {
        let newline = self.newline;
        let property_text = properties
            .iter()
            .map(|_| Node {
                lead: String::new(),
                text: None,
            })
            .collect();
        Entity {
            id: self.fresh_id(),
            order: (0..properties.len()).map(Part::Property).collect(),
            properties,
            brushes: Vec::new(),
            property_text,
            lead: String::new(),
            label: None,
            open: format!("{{{newline}"),
            tail: String::new(),
            close: format!("}}{newline}"),
        }
    }

    /// `source` again as new nodes, printed as it is but for the comment and
    /// the text before it and each brush.
    pub(crate) fn copy_entity(&mut self, source: &Entity) -> Entity {
        let mut copy = source.clone();
        copy.id = self.fresh_id();
        copy.lead.clear();
        copy.label = None;
        copy.brushes = source
            .brushes
            .iter()
            .map(|brush| self.copy_brush(brush))
            .collect();
        copy
    }

    /// `source` again as a new node, as [`Document::copy_entity`].
    pub(crate) fn copy_brush(&mut self, source: &Brush) -> Brush {
        let mut copy = source.clone();
        copy.id = self.fresh_id();
        copy.lead.clear();
        copy.label = None;
        copy
    }

    /// Remove the entity at `position`; the text before it joins what
    /// follows.
    pub(crate) fn remove_entity(&mut self, position: usize) -> Entity {
        let entity = self.entities.remove(position);
        match self.entities.get_mut(position) {
            Some(next) => next.lead.insert_str(0, &entity.lead),
            None => self.trailing.insert_str(0, &entity.lead),
        }
        entity
    }

    /// Move the entities `ids`, in that order, to follow entity `after`, or
    /// to the end for `None`. The text before each stays where it was, as
    /// when a node is removed.
    pub(crate) fn move_entities(&mut self, ids: &[NodeId], after: Option<NodeId>) {
        let places: HashMap<NodeId, usize> =
            ids.iter().enumerate().map(|(at, &id)| (id, at)).collect();
        let mut moved: Vec<Option<Entity>> = ids.iter().map(|_| None).collect();
        let mut kept = Vec::with_capacity(self.entities.len());
        let mut lead = String::new();
        for mut entity in std::mem::take(&mut self.entities) {
            entity.lead.insert_str(0, &std::mem::take(&mut lead));
            match places.get(&entity.id) {
                Some(&at) => {
                    lead = std::mem::take(&mut entity.lead);
                    moved[at] = Some(entity);
                }
                None => kept.push(entity),
            }
        }
        self.trailing.insert_str(0, &lead);
        let position = after
            .and_then(|id| kept.iter().position(|entity| entity.id == id))
            .map_or(kept.len(), |at| at + 1);
        kept.splice(position..position, moved.into_iter().flatten());
        self.entities = kept;
    }
}

impl Brush {
    /// Give the brush `faces`. Text before each face line stays where it
    /// was, by position, as the faces under it change; text before a line
    /// the brush no longer has joins the brush's tail.
    pub(crate) fn set_faces(&mut self, mut faces: Vec<Face>) {
        let mut leads: Vec<String> = self
            .faces
            .iter_mut()
            .map(|face| std::mem::take(&mut face.source.lead))
            .collect();
        for face in &mut faces {
            face.source.lead.clear();
        }
        let extra: String = leads.drain(faces.len().min(leads.len())..).collect();
        for (face, lead) in faces.iter_mut().zip(leads) {
            face.source.lead = lead;
        }
        self.tail.insert_str(0, &extra);
        self.faces = faces;
    }
}

impl Face {
    /// Give the face texture `name`. A line as read keeps every other byte:
    /// only the name's token changes, quoted as TrenchBroom quotes it, so
    /// its alignment fields keep their text. A line an earlier operation
    /// changed already prints whole through `style`.
    pub(crate) fn set_texture(&mut self, name: &str) {
        if let Some(text) = &mut self.source.text {
            match super::texture_span(text) {
                Some(span) => text.replace_range(span, &style::texture_name(name)),
                // A line the parser read always has its token; reprint
                // rather than guess.
                None => self.source.text = None,
            }
        }
        self.surface.texture = name.to_string();
    }
}
