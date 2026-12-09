//! Changing a document tree. A removed node passes the text before it to the
//! node that follows, so comments and blank lines around it stay where they
//! were.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::{Entity, Part};

impl Entity {
    /// Remove the brushes `remove` names, by index, keeping the order of the
    /// rest. Each removed brush takes its label and lines with it; the text
    /// before it joins whatever follows.
    pub(crate) fn remove_brushes(&mut self, remove: &[bool]) {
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
                        None => carry.push_str(&brush.lead),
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
    }
}
