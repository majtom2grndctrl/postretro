// What answers a hit: a surface's, a body's or the mod's block, and what the
// weapon does to it.
// See: context/lib/entity_model.md §8

use std::collections::BTreeMap;
use std::sync::LazyLock;

use super::particles::{ENGINE_BLOOD, ENGINE_DUST};

/// One answer to a hit. Every response a hit can have joins here as a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactResponse {
    /// The effect to throw, by name. `None`, authored `false`, throws nothing.
    pub particles: Option<String>,
}

/// How a surface, a body or a mod default answers a hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactBlock {
    /// Any hit whose damage type has no row.
    pub any: ImpactResponse,
    /// By damage type name.
    pub by_damage_type: BTreeMap<String, ImpactResponse>,
}

impl ImpactBlock {
    /// Every hit throws `effect`.
    pub fn throwing(effect: &str) -> Self {
        Self {
            any: ImpactResponse {
                particles: Some(effect.to_owned()),
            },
            by_damage_type: BTreeMap::new(),
        }
    }

    /// The answer to a hit of `damage_type`.
    pub fn response(&self, damage_type: Option<&str>) -> &ImpactResponse {
        damage_type
            .and_then(|name| self.by_damage_type.get(name))
            .unwrap_or(&self.any)
    }

    /// Drop each row whose damage type `is_registered` refuses, with a warning.
    /// `at` is the block's key path; the rest of the block stands.
    pub fn drop_unregistered_types(
        &mut self,
        scope: &str,
        at: &str,
        is_registered: impl Fn(&str) -> bool,
    ) {
        self.by_damage_type.retain(|name, _| {
            let registered = is_registered(name);
            if !registered {
                log::warn!(
                    "[Scripting] {scope}: {at}.byDamageType.{name} names no registered damage type; the row was dropped"
                );
            }
            registered
        });
    }
}

/// The mod's answers where a target names none of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImpactDefaults {
    /// A texture no surface claims. `None` keeps the engine's.
    pub surface: Option<ImpactBlock>,
    /// A body whose descriptor names none. `None` keeps the engine's.
    pub body: Option<ImpactBlock>,
}

impl ImpactDefaults {
    pub fn surface(&self) -> &ImpactBlock {
        static ENGINE: LazyLock<ImpactBlock> = LazyLock::new(|| ImpactBlock::throwing(ENGINE_DUST));
        self.surface.as_ref().unwrap_or(&ENGINE)
    }

    pub fn body(&self) -> &ImpactBlock {
        static ENGINE: LazyLock<ImpactBlock> =
            LazyLock::new(|| ImpactBlock::throwing(ENGINE_BLOOD));
        self.body.as_ref().unwrap_or(&ENGINE)
    }
}

/// What a weapon does to the effect its target throws, by effect name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeaponImpactThrow {
    /// Thrown beside the target's own.
    Add(String),
    /// Thrown instead of it, a damage type's row included.
    Replace(String),
}

/// What a weapon brings to every contact it makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponImpactBlock {
    pub particles: WeaponImpactThrow,
}
