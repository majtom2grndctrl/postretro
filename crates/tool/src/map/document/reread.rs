//! Reading back what an edit changed: each changed node from the text it
//! prints, so the tree is the one a parse of the whole text gives.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::parse::{line_ending, split_label};
use super::{Block, Body, Brush, Document, Entity, Label, Shared};

impl Document {
    /// Print each node changed since it was parsed and take what its text
    /// reads back as. `Err` says what the text reads otherwise than the
    /// node says. `corrupt` is a test's way to make a printed text wrong.
    pub(crate) fn reread(&mut self, corrupt: &dyn Fn(&mut String)) -> Result<(), String> {
        let newline = self.newline;
        let last = self.entities.len().saturating_sub(1);
        for at in 0..self.entities.len() {
            let entity = &self.entities[at];
            // Only a file's last line can lack its ending; an entity, or the
            // text a moved one left, now follows it.
            let followed = at < last || !self.trailing.is_empty();
            if followed && !entity.close.ends_with('\n') {
                self.entities[at].edit().close.push_str(newline);
            }
            let entity = &mut self.entities[at];
            relabel(&mut entity.lead, &mut entity.label, "entity");
            if entity.body.is_parsed() {
                continue;
            }
            let brushes: Vec<Brush> = entity
                .brushes
                .iter()
                .enumerate()
                .map(|(held, brush)| {
                    reread_brush(brush, newline, corrupt)
                        .map_err(|fault| format!("{fault} (entity {at}, brush {held})"))
                })
                .collect::<Result<_, _>>()?;
            let mut body = reread_body(entity, newline, corrupt)
                .map_err(|fault| format!("{fault} (entity {at})"))?;
            body.brushes = brushes;
            entity.body = Shared::parsed(body);
        }
        if self.mixed_endings {
            self.newline = line_ending(&self.print());
        }
        Ok(())
    }
}

/// A comment an edit moved can stand where the parser reads a node's label.
fn relabel(lead: &mut String, label: &mut Option<Label>, kind: &str) {
    if label.is_none() && !lead.is_empty() {
        (*lead, *label) = split_label(std::mem::take(lead), kind);
    }
}

/// `brush` as its text reads.
fn reread_brush(
    brush: &Brush,
    newline: &str,
    corrupt: &dyn Fn(&mut String),
) -> Result<Brush, String> {
    let mut read = brush.clone();
    relabel(&mut read.lead, &mut read.label, "brush");
    if brush.block.is_parsed() {
        return Ok(read);
    }
    let mut text = format!("{{{newline}");
    super::print::print_block(brush, newline, &mut text);
    corrupt(&mut text);
    text.push('}');
    let parsed = one_entity(text)?;
    let [block] = &parsed.brushes[..] else {
        return Err("has an unplanned brush count".to_string());
    };
    if !brush.block.same_faces(&block.block) {
        return Err("has an unplanned brush".to_string());
    }
    read.block = block.block.clone();
    Ok(read)
}

/// The keys of `entity` and the text around them as they read, its brushes
/// left out.
fn reread_body(
    entity: &Entity,
    newline: &str,
    corrupt: &dyn Fn(&mut String),
) -> Result<Body, String> {
    let mut text = String::new();
    super::print::print_body(entity, newline, &mut text, |_, _| {});
    corrupt(&mut text);
    let parsed = one_entity(text)?;
    if parsed.properties != entity.properties {
        return Err("has unplanned keys".to_string());
    }
    Ok(Body {
        brushes: Vec::new(),
        order: entity.order.clone(),
        ..Body::clone(&parsed.body)
    })
}

fn one_entity(text: String) -> Result<Entity, String> {
    let mut parsed = Document::parse(text).map_err(|error| format!("does not parse ({error})"))?;
    match (parsed.entities.pop(), parsed.entities.is_empty()) {
        (Some(entity), true) if parsed.trailing.is_empty() => Ok(entity),
        _ => Err("has an unplanned entity count".to_string()),
    }
}

impl Block {
    /// Whether `other` holds the same faces, by value.
    pub(crate) fn same_faces(&self, other: &Self) -> bool {
        self.faces.len() == other.faces.len()
            && self
                .faces
                .iter()
                .zip(&other.faces)
                .all(|(x, y)| x.points == y.points && x.surface == y.surface)
    }
}

#[cfg(test)]
impl Document {
    /// What a tree holds beyond its node ids, to compare two whole.
    pub(crate) fn told(&self) -> String {
        let told = |label: &Option<Label>| {
            let label = label.as_ref();
            label.map(|label| format!("{}{}{}", label.before, label.number, label.after))
        };
        let mut out = format!("{:?} {:?}\n", self.newline, self.trailing);
        for entity in &self.entities {
            let Body {
                properties,
                brushes,
                property_text,
                order,
                open,
                tail,
                close,
            } = &*entity.body;
            let place = (&entity.lead, told(&entity.label), open, tail, close);
            out += &format!("{place:?} {properties:?} {property_text:?} {order:?}\n");
            for brush in brushes {
                let place = (&brush.lead, told(&brush.label));
                out += &format!("{place:?} {:?}\n", *brush.block);
            }
        }
        out
    }
}
