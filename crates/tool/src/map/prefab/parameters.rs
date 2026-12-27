//! A prefab's parameters: the keys it protects, each with the prefab's own
//! value, in the form `place` takes them.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use super::content::protected_keys;
use super::refused::LABEL;
use crate::map::view::View;

/// A key of one entity the prefab protects.
pub(crate) struct Parameter {
    /// The entity, by its place in the view.
    pub(crate) entity: usize,
    pub(crate) label: String,
    pub(crate) key: String,
}

impl Parameter {
    /// How `place` takes it: `<label>.<key>`.
    pub(crate) fn name(&self) -> String {
        format!("{}.{}", self.label, self.key)
    }
}

/// The parameters of a prefab, file order. An entity with no label has none:
/// `place` refuses the prefab.
pub(crate) fn parameters(view: &View<'_>) -> Vec<Parameter> {
    let entities = (0..view.entities.len()).map(|at| (at, view.entity(at)));
    entities
        .filter_map(|(at, entity)| Some((at, entity, entity.property(LABEL)?)))
        .flat_map(|(entity, held, label)| {
            let keys = protected_keys(held).into_iter();
            keys.map(move |key| Parameter {
                entity,
                label: label.to_string(),
                key,
            })
        })
        .collect()
}

/// Each parameter as `place` takes it, with the prefab's value:
/// `<label>.<key>=<value>`, and no `=` where it holds none.
pub(crate) fn listed(view: &View<'_>) -> Vec<String> {
    let parameters = parameters(view).into_iter();
    parameters
        .map(|held| match view.entity(held.entity).property(&held.key) {
            Some(value) => format!("{}={value}", held.name()),
            None => held.name(),
        })
        .collect()
}
