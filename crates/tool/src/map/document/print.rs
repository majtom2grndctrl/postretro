//! Printing a document tree: clean nodes as their source text, changed ones
//! through `style`.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::{Brush, Document, Entity, Label, Part};
use crate::map::style;

impl Document {
    /// The file the tree stands for.
    pub(crate) fn print(&self) -> String {
        let mut out = String::with_capacity(self.source.len());
        for entity in &self.entities {
            // Only a file's last line can lack its line ending; an entity
            // added after it starts a line of its own.
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(self.newline);
            }
            self.print_entity(entity, &mut out);
        }
        out.push_str(&self.trailing);
        out
    }

    pub(crate) fn print_entity(&self, entity: &Entity, out: &mut String) {
        out.push_str(&entity.lead);
        print_label(entity.label.as_ref(), out);
        out.push_str(&entity.open);
        for part in &entity.order {
            match *part {
                Part::Property(index) => {
                    let node = &entity.property_text[index];
                    out.push_str(&node.lead);
                    match &node.text {
                        Some(text) => out.push_str(text),
                        None => {
                            let (key, value) = &entity.properties[index];
                            out.push_str(&style::property_line(key, value, self.newline));
                        }
                    }
                }
                Part::Brush(index) => self.print_brush(&entity.brushes[index], out),
            }
        }
        out.push_str(&entity.tail);
        out.push_str(&entity.close);
    }

    pub(crate) fn print_brush(&self, brush: &Brush, out: &mut String) {
        out.push_str(&brush.lead);
        print_label(brush.label.as_ref(), out);
        self.print_block(brush, out);
    }

    /// A brush from its opening brace line through its closing one.
    fn print_block(&self, brush: &Brush, out: &mut String) {
        out.push_str(&brush.open);
        for face in &brush.faces {
            out.push_str(&face.source.lead);
            match &face.source.text {
                Some(text) => out.push_str(text),
                None => out.push_str(&style::face_line(face, self.newline)),
            }
        }
        out.push_str(&brush.tail);
        out.push_str(&brush.close);
    }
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
        self.print_block(brush, &mut out);
        out
    }
}
