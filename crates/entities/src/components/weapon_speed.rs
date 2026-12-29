// Weapon speeds in force on a wielder: how fast it switches, reloads and
// swings, whichever weapon it holds. Host-only: a client's pawn never carries
// the component, and learns its own switch speed from its tuning payload.
// See: context/lib/entity_model.md §Components · context/lib/scripting.md §11 (Adopters)

use serde::{Deserialize, Serialize};

use crate::registry::{EntityId, EntityRegistry};
use postretro_foundation::defense::clamp_parameter;
use postretro_foundation::{NumberOrIr, WEAPON_SPEED_RANGE, WeaponSpeedDescriptor};

/// The speed of a wielder with no `weaponSpeed` entry: every authored duration
/// as written.
pub const NEUTRAL_WEAPON_SPEED: f32 = 1.0;

/// A wielder's speeds in force: literals bound at spawn, or the last good
/// evaluation. Only an entity whose descriptor authors `weaponSpeed` carries
/// one, so the per-tick step visits only those.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeaponSpeedComponent {
    /// Canonical name of the descriptor the speeds came from: the key the
    /// host's bound expressions are found by.
    #[serde(default)]
    pub descriptor: Option<String>,
    /// Divides the lower and raise times.
    pub switch: f32,
    /// Divides the reload time.
    pub reload: f32,
    /// Divides a strike's swing, window and chain, and the recovery after it.
    #[serde(default = "neutral_weapon_speed")]
    pub attack: f32,
}

fn neutral_weapon_speed() -> f32 {
    NEUTRAL_WEAPON_SPEED
}

impl WeaponSpeedComponent {
    /// Materialize from a descriptor at spawn. An expression holds the neutral
    /// speed until its first good evaluation.
    pub fn from_descriptor(desc: &WeaponSpeedDescriptor, descriptor: Option<&str>) -> Self {
        Self::refreshed(None, desc, descriptor)
    }

    /// Rebuild from an edited descriptor on hot reload. A literal applies at
    /// once and an omitted entry is neutral; an expression keeps the live last
    /// good speed until it evaluates.
    pub fn refreshed(
        live: Option<&Self>,
        desc: &WeaponSpeedDescriptor,
        descriptor: Option<&str>,
    ) -> Self {
        let [switch, reload, attack] = live.map_or([NEUTRAL_WEAPON_SPEED; 3], |live| {
            [live.switch, live.reload, live.attack]
        });
        Self {
            descriptor: descriptor.map(str::to_string),
            switch: seeded_speed(desc.switch.as_ref(), switch),
            reload: seeded_speed(desc.reload.as_ref(), reload),
            attack: seeded_speed(desc.attack.as_ref(), attack),
        }
    }
}

/// An entry's speed before any evaluation of the descriptor being installed.
fn seeded_speed(entry: Option<&NumberOrIr>, last_good: f32) -> f32 {
    match entry {
        None => NEUTRAL_WEAPON_SPEED,
        Some(NumberOrIr::Literal(literal)) => {
            clamp_parameter(*literal, WEAPON_SPEED_RANGE).unwrap_or(NEUTRAL_WEAPON_SPEED)
        }
        Some(NumberOrIr::Ir(_)) => last_good,
    }
}

/// The host's evaluator of expression speeds, installed on the registry by the
/// simulation. A connected client evaluates nothing.
pub trait WeaponSpeedSource {
    /// Evaluate `component`'s expression entries for `entity` against the live
    /// store, writing each good result clamped into the authored range and
    /// keeping the speed in force on a fault, with one warning per descriptor
    /// and entry. Literal entries are never evaluated.
    fn evaluate(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut WeaponSpeedComponent,
    );

    /// [`Self::evaluate`] from the tick-start step: an expression that reads
    /// only global values evaluates once per descriptor and entry that tick
    /// and shares its result.
    fn evaluate_at_tick_start(
        &self,
        registry: &EntityRegistry,
        entity: EntityId,
        component: &mut WeaponSpeedComponent,
    );
}

/// Evaluate `id`'s speeds now, on the paths where the next tick start is too
/// late: spawn, seat bind, join seed, respawn and hot reload.
pub fn evaluate_weapon_speeds_now(registry: &mut EntityRegistry, id: EntityId) {
    let Some(source) = registry.weapon_speeds().cloned() else {
        return;
    };
    let Ok(component) = registry.get_component::<WeaponSpeedComponent>(id) else {
        return;
    };
    let mut component = component.clone();
    source.evaluate(registry, id, &mut component);
    let _ = registry.set_component(id, component);
}

/// The speed `wielder` lowers and raises its weapons at.
#[must_use]
pub fn switch_speed(registry: &EntityRegistry, wielder: EntityId) -> f32 {
    registry
        .get_component::<WeaponSpeedComponent>(wielder)
        .map_or(NEUTRAL_WEAPON_SPEED, |speeds| speeds.switch)
}

/// The speed `wielder` reloads at.
#[must_use]
pub fn reload_speed(registry: &EntityRegistry, wielder: EntityId) -> f32 {
    registry
        .get_component::<WeaponSpeedComponent>(wielder)
        .map_or(NEUTRAL_WEAPON_SPEED, |speeds| speeds.reload)
}

/// The speed `wielder` swings its strikes at.
#[must_use]
pub fn attack_speed(registry: &EntityRegistry, wielder: EntityId) -> f32 {
    registry
        .get_component::<WeaponSpeedComponent>(wielder)
        .map_or(NEUTRAL_WEAPON_SPEED, |speeds| speeds.attack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Transform;
    use postretro_foundation::{IrNode, IrValue};

    fn expression() -> NumberOrIr {
        NumberOrIr::Ir(IrNode::Const {
            value: IrValue::Number(3.0),
        })
    }

    #[test]
    fn a_wielder_without_the_block_acts_at_speed_one() {
        let mut registry = EntityRegistry::new();
        let bare = registry.spawn(Transform::default());
        assert_eq!(switch_speed(&registry, bare), 1.0);
        assert_eq!(reload_speed(&registry, bare), 1.0);
        assert_eq!(attack_speed(&registry, bare), 1.0);

        let quick = registry.spawn(Transform::default());
        let authored = WeaponSpeedDescriptor {
            switch: Some(NumberOrIr::Literal(2.0)),
            attack: Some(NumberOrIr::Literal(20.0)),
            ..Default::default()
        };
        registry
            .set_component(
                quick,
                WeaponSpeedComponent::from_descriptor(&authored, Some("quick")),
            )
            .unwrap();
        assert_eq!(switch_speed(&registry, quick), 2.0);
        assert_eq!(reload_speed(&registry, quick), 1.0);
        assert_eq!(attack_speed(&registry, quick), 10.0, "held to the range");
    }

    #[test]
    fn refreshed_keeps_the_last_good_speed_only_for_an_expression() {
        let live = WeaponSpeedComponent {
            descriptor: Some("quick".to_string()),
            switch: 1.5,
            reload: 2.5,
            attack: 3.5,
        };
        let edited = WeaponSpeedDescriptor {
            switch: Some(expression()),
            reload: Some(NumberOrIr::Literal(4.0)),
            attack: Some(expression()),
        };
        let kept = WeaponSpeedComponent::refreshed(Some(&live), &edited, Some("quick"));
        assert_eq!((kept.switch, kept.reload, kept.attack), (1.5, 4.0, 3.5));

        let dropped = WeaponSpeedDescriptor {
            reload: Some(expression()),
            ..Default::default()
        };
        let kept = WeaponSpeedComponent::refreshed(Some(&live), &dropped, Some("quick"));
        assert_eq!((kept.switch, kept.reload, kept.attack), (1.0, 2.5, 1.0));
    }
}
