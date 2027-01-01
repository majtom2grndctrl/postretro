//! The values of its own an instance holds, as the words that give them to
//! one a `place` puts in its stead, and those no word can give it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;

use super::Here;
use crate::map::document::Entity;
use crate::map::edit::facing::{carried_origin, turned};
use crate::map::index::descriptor::shell_word;
use crate::map::index::number;
use crate::map::merge_brushes::linked::Motion;
use crate::map::prefab::content::protected_keys;
use crate::map::prefab::refused::LABEL;
use crate::map::prefab::unprotected::is_plain;
use crate::map::prefab::{Keeps, Pairs, Side, some_of};
use crate::map::view::ObjectId;
use crate::map::view::reading::parse_origin;

#[derive(Default)]
pub(super) struct Given {
    /// As they stand after the `place`.
    pub(super) words: String,
    /// Each value it cannot give, as a message names it.
    left: Vec<String>,
}

impl Given {
    /// The values the instance `group` holds that are not those of `prefab`:
    /// all an update would keep, each with the entity of the prefab it would
    /// go to. `at` is where the prefab goes.
    pub(super) fn of(here: &Here<'_>, group: usize, prefab: &Side<'_, '_>, at: &Motion) -> Self {
        let view = &here.index.view;
        let instance = Side::instance(view, group, at);
        let pairs = Pairs::of(prefab, &instance);
        let keeps = Keeps::of(view, group);
        let stands_for: HashMap<usize, usize> = pairs
            .entities
            .iter()
            .map(|(&own, &held)| (held, own))
            .collect();
        let doubted = |held: usize| pairs.unsettled.iter().any(|set| set.theirs.contains(&held));
        let mut given = Self::default();
        for held in instance.contents.entities() {
            let entity = view.entity(held);
            let own = stands_for.get(&held).filter(|_| !doubted(held));
            let own = own.map(|&own| prefab.contents.view.entity(own));
            // As a rebuild takes it: another label is another entity.
            let own = own.filter(|own| label(entity).is_none() || label(entity) == label(own));
            let takes = own.filter(|own| label(own).is_some());
            let takes = takes.map(protected_keys).unwrap_or_default();
            let mut keys = protected_keys(entity);
            if keeps == Keeps::Every {
                let plain = entity.properties.iter().map(|(key, _)| key);
                for key in takes.iter().chain(plain.filter(|key| is_plain(key))) {
                    if !keys.contains(key) {
                        keys.push(key.clone());
                    }
                }
            }
            let in_frame = InFrame::of(here, entity, at);
            for key in keys {
                let value = in_frame.value(&key);
                let stands = own.and_then(|own| own.property(&key));
                if own.is_some() && in_frame.is_same(&key, value.as_deref(), stands) {
                    continue;
                }
                match (&value, own.and_then(label)) {
                    (Some(value), Some(label)) if takes.contains(&key) => {
                        given.words.push(' ');
                        given.words += &shell_word(&format!("{label}.{key}={value}"));
                    }
                    _ => {
                        let named = here.index.shell_descriptor(ObjectId::Entity(held));
                        given.left.push(match entity.property(&key) {
                            Some(value) => format!("`{key}={value}` of {named}"),
                            None => format!("that {named} has no `{key}`"),
                        });
                    }
                }
            }
        }
        given
    }

    /// `but` and what it cannot give, or nothing.
    pub(super) fn left_out(&self) -> String {
        match self.left.is_empty() {
            true => String::new(),
            false => format!(
                ", but for {}, which no `place` gives it,",
                some_of(&self.left)
            ),
        }
    }
}

fn label(entity: &Entity) -> Option<&str> {
    let label = entity.property(LABEL)?;
    (!label.trim().is_empty()).then_some(label)
}

/// An entity's values as they are in the frame of its prefab.
struct InFrame<'e> {
    entity: &'e Entity,
    facing: Option<(String, String)>,
    origin: Option<String>,
}

impl<'e> InFrame<'e> {
    fn of(here: &Here<'_>, entity: &'e Entity, at: &Motion) -> Self {
        let back = at.inverse();
        let class = here.definitions.of_entity(entity);
        let facing = turned(&class, &entity.properties, back.rotation);
        let origin = entity.property("origin").map(|held| {
            let held = parse_origin(Some(held));
            let origin = carried_origin(&back, &class, held).unwrap_or_else(|| back.point(held));
            number::point(origin).replace(',', " ")
        });
        Self {
            entity,
            facing: facing
                .ok()
                .flatten()
                .map(|(key, value)| (key.to_string(), value)),
            origin,
        }
    }

    fn value(&self, key: &str) -> Option<String> {
        match &self.facing {
            Some((facing, value)) if facing == key => return Some(value.clone()),
            _ if key == "origin" => return self.origin.clone(),
            _ => {}
        }
        self.entity.property(key).map(str::to_string)
    }

    fn is_same(&self, key: &str, held: Option<&str>, own: Option<&str>) -> bool {
        const ORIGIN: f64 = 0.05;
        held == own || key == "origin" && parse_origin(held).abs_diff_eq(parse_origin(own), ORIGIN)
    }
}
