//! The texts objects share or could print: which objects hold one geometric
//! form, and which of its forms each entity prints.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::borrow::Cow;
use std::collections::HashMap;

use crate::map::view::ObjectId;

/// The objects of one geometric form. Nearly every form has one holder, and
/// a list for each would be most of what building an index does.
#[derive(Clone)]
pub(super) enum Holders {
    One(ObjectId),
    Several(Vec<ObjectId>),
}

impl Holders {
    pub(super) fn push(&mut self, object: ObjectId) {
        match self {
            Self::One(first) => *self = Self::Several(vec![*first, object]),
            Self::Several(objects) => objects.push(object),
        }
    }

    pub(super) fn as_slice(&self) -> &[ObjectId] {
        match self {
            Self::One(object) => std::slice::from_ref(object),
            Self::Several(objects) => objects,
        }
    }
}

/// The texts one entity could print, in print order.
pub(super) struct Forms<'d> {
    /// Its label, then its name.
    pub(super) identities: Vec<String>,
    /// Its geometric form, `~N` included, which no other object shares.
    pub(super) shape: Cow<'d, str>,
}

impl<'d> Forms<'d> {
    pub(super) fn only(shape: Cow<'d, str>) -> Self {
        Self {
            identities: Vec::new(),
            shape,
        }
    }

    pub(super) fn text(&self, at: usize) -> &str {
        self.identities.get(at).map_or(&self.shape, String::as_str)
    }

    pub(super) fn take(mut self, at: usize) -> Cow<'d, str> {
        if at < self.identities.len() {
            Cow::Owned(self.identities.swap_remove(at))
        } else {
            self.shape
        }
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
pub(super) fn first_unique_forms<'d>(forms: Vec<Forms<'d>>, regions: &[&str]) -> Vec<Cow<'d, str>> {
    let mut chosen = vec![0; forms.len()];
    loop {
        // How many print each text an entity could fall from: few of a
        // large map's texts are such.
        let mut printed: HashMap<&str, usize> = forms
            .iter()
            .flat_map(|own| &own.identities)
            .map(|text| (text.as_str(), 0))
            .collect();
        if printed.is_empty() {
            break;
        }
        let current = forms.iter().zip(&chosen).map(|(own, &at)| own.text(at));
        for text in current.chain(regions.iter().copied()) {
            if let Some(count) = printed.get_mut(text) {
                *count += 1;
            }
        }
        let falling: Vec<usize> = (0..forms.len())
            .filter(|&entity| {
                let identity = forms[entity].identities.get(chosen[entity]);
                identity.is_some_and(|text| printed[text.as_str()] > 1)
            })
            .collect();
        if falling.is_empty() {
            break;
        }
        for entity in falling {
            chosen[entity] += 1;
        }
    }
    let chosen = forms.into_iter().zip(chosen);
    chosen.map(|(own, at)| own.take(at)).collect()
}
