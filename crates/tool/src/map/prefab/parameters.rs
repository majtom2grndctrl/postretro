//! A prefab's parameters: the keys it protects, each with the prefab's own
//! value, in the form `place` takes them.

use super::content::protected_keys;
use super::refused::LABEL;
use crate::map::view::View;

/// `<label>.<key>=<value>` for each protected key; without the `=` where the
/// prefab holds no value. An entity with no label has none: `place` refuses
/// the prefab.
pub(crate) fn parameters(view: &View<'_>) -> Vec<String> {
    let entities = (0..view.entities.len()).map(|at| view.entity(at));
    entities
        .filter_map(|entity| Some((entity, entity.property(LABEL)?)))
        .flat_map(|(entity, label)| {
            protected_keys(entity)
                .into_iter()
                .map(move |key| match entity.property(&key) {
                    Some(value) => format!("{label}.{key}={value}"),
                    None => format!("{label}.{key}"),
                })
        })
        .collect()
}
