//! Printing a document tree: clean nodes as their source text, changed ones
//! through `style`.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::{Block, Body, Brush, Document, Entity, Label, Part};
use crate::map::style;

impl Document {
    /// The file the tree stands for.
    pub(crate) fn print(&self) -> String {
        let mut out = String::new();
        for entity in &self.entities {
            // Only a file's last line can lack its line ending; an entity
            // added after it starts a line of its own.
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(self.newline);
            }
            self.print_entity(entity, &mut out);
        }
        // As above, for the text a moved entity left at the end.
        if !self.trailing.is_empty() && !out.ends_with('\n') {
            out.push_str(self.newline);
        }
        out.push_str(&self.trailing);
        out
    }

    pub(crate) fn print_entity(&self, entity: &Entity, out: &mut String) {
        out.push_str(&entity.lead);
        print_label(entity.label.as_ref(), out);
        print_body(entity, self.newline, out, |brush, out| {
            self.print_brush(brush, out);
        });
    }

    pub(crate) fn print_brush(&self, brush: &Brush, out: &mut String) {
        out.push_str(&brush.lead);
        print_label(brush.label.as_ref(), out);
        print_block(brush, self.newline, out);
    }
}

/// An entity from its opening brace line through its closing one, each brush
/// as `print_brush` prints it.
pub(super) fn print_body(
    body: &Body,
    newline: &str,
    out: &mut String,
    print_brush: impl Fn(&Brush, &mut String),
) {
    out.push_str(&body.open);
    for part in &body.order {
        match *part {
            Part::Property(index) => {
                let node = &body.property_text[index];
                out.push_str(&node.lead);
                match &node.text {
                    Some(text) => out.push_str(text),
                    None => {
                        let (key, value) = &body.properties[index];
                        out.push_str(&style::property_line(key, value, newline));
                    }
                }
            }
            Part::Brush(index) => print_brush(&body.brushes[index], out),
        }
    }
    out.push_str(&body.tail);
    out.push_str(&body.close);
}

/// A brush from its opening brace line through its closing one.
pub(super) fn print_block(block: &Block, newline: &str, out: &mut String) {
    out.push_str(&block.open);
    for face in &block.faces {
        out.push_str(&face.source.lead);
        match &face.source.text {
            Some(text) => out.push_str(text),
            None => out.push_str(&style::face_line(face, newline)),
        }
    }
    out.push_str(&block.tail);
    out.push_str(&block.close);
}

fn print_label(label: Option<&Label>, out: &mut String) {
    if let Some(label) = label {
        out.push_str(&label.before);
        out.push_str(&label.number.to_string());
        out.push_str(&label.after);
    }
}

impl Document {
    /// One brush as it prints, from its opening brace line through its
    /// closing one: without its label or the text before it.
    pub(crate) fn brush_text(&self, brush: &Brush) -> String {
        let mut out = String::new();
        print_block(brush, self.newline, &mut out);
        out
    }
}
