// Heat live state carried by a weapon instance, plus the author-facing weapon
// feed classification (`player.weaponFeed`).
// See: context/lib/entity_model.md §Components (Weapon resources) · context/lib/items.md §1

use serde::{Deserialize, Serialize};

use crate::components::weapon::{WeaponComponent, ammo_tuning};
use crate::data_descriptors::{HeatResource, OverheatBehavior, WeaponDescriptor};

/// Which feed readout a weapon in hand uses (`player.weaponFeed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponFeedKind {
    None,
    Magazine,
    Direct,
    Heat,
}

/// Author-facing names of every [`WeaponFeedKind`]. The engine-state catalog
/// declares its `player.weaponFeed` enum from this list.
pub const WEAPON_FEED_KIND_NAMES: &[&str] = &[
    WeaponFeedKind::None.as_str(),
    WeaponFeedKind::Magazine.as_str(),
    WeaponFeedKind::Direct.as_str(),
    WeaponFeedKind::Heat.as_str(),
];

impl WeaponFeedKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Magazine => "magazine",
            Self::Direct => "direct",
            Self::Heat => "heat",
        }
    }
}

/// Heat tuning plus its live accumulator. The overheat latch lives here, not in
/// `WieldableState`: lowering overwrites the state machine, and a quick switch
/// must not clear an overheat.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeaponHeat {
    pub tuning: HeatResource,
    /// Clamped to `0..=tuning.overheat_at`.
    pub heat: f32,
    /// Set by the shot that reaches `overheat_at`; cleared only at heat 0.
    pub overheated: bool,
    /// Milliseconds since the last accepted shot.
    pub idle_ms: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveHeatStats {
    pub heat_per_shot: f32,
    pub overheat_at: f32,
    pub cool_per_second: f32,
    pub cool_delay_ms: f32,
    pub overheat_behavior: OverheatBehavior,
}

impl WeaponHeat {
    pub fn fresh(tuning: HeatResource) -> Self {
        Self {
            tuning,
            heat: 0.0,
            overheated: false,
            idle_ms: 0.0,
        }
    }

    /// Hot reload within the heat kind: new tuning, live values kept inside the
    /// new bounds. The latch survives so a reload cannot end a lockout early.
    pub fn retune(&mut self, tuning: HeatResource) {
        self.tuning = tuning;
        self.heat = self.heat.clamp(0.0, tuning.overheat_at);
    }

    pub fn effective(&self) -> EffectiveHeatStats {
        EffectiveHeatStats {
            heat_per_shot: self.tuning.per_shot,
            overheat_at: self.tuning.overheat_at,
            cool_per_second: self.tuning.cool_per_second,
            cool_delay_ms: self.tuning.cool_delay_ms,
            overheat_behavior: self.tuning.overheat_behavior,
        }
    }
}

impl WeaponComponent {
    /// The feed readout this instance runs (`player.weaponFeed`).
    pub fn feed_kind(&self) -> WeaponFeedKind {
        debug_assert!(
            usize::from(self.ammo.is_some()) + usize::from(self.heat.is_some()) <= 1,
            "weapon carries both ammo and heat"
        );
        match (&self.ammo, &self.heat) {
            (Some(ammo), _) if ammo.capacity.is_some() => WeaponFeedKind::Magazine,
            (Some(_), _) => WeaponFeedKind::Direct,
            (None, Some(_)) => WeaponFeedKind::Heat,
            (None, None) => WeaponFeedKind::None,
        }
    }

    /// Whether this weapon spends directly from its carrier's [`AmmoReserve`]
    /// without a magazine.
    pub fn has_direct_ammo(&self) -> bool {
        self.ammo
            .as_ref()
            .is_some_and(|ammo| ammo.capacity.is_none())
    }

    /// Hot reload of the resource tuning. Same-kind heat retunes and keeps live
    /// values; switching from non-magazine into magazine ammo loads a full
    /// magazine because no magazine of that weapon was previously live.
    pub(super) fn refresh_resource(&mut self, desc: &WeaponDescriptor) {
        let had_magazine = self
            .ammo
            .as_ref()
            .is_some_and(|ammo| ammo.capacity.is_some());
        self.ammo = ammo_tuning(desc);
        if let Some(capacity) = self.ammo.as_ref().and_then(|ammo| ammo.capacity) {
            if !had_magazine {
                self.magazine = capacity;
            }
        } else if self.ammo.is_some() || desc.heat.is_some() {
            self.magazine = 0;
        }
        match (desc.heat.as_ref(), self.heat.as_mut()) {
            (Some(tuning), Some(heat)) => heat.retune(*tuning),
            _ => self.heat = fresh_heat(desc),
        }
    }
}

/// Spawn-state heat for a descriptor; `None` when the weapon has no `heat` block.
pub(super) fn fresh_heat(desc: &WeaponDescriptor) -> Option<WeaponHeat> {
    desc.heat.map(WeaponHeat::fresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_descriptors::{AmmoResource, ResolutionMode};

    fn descriptor(ammo: Option<AmmoResource>, heat: Option<HeatResource>) -> WeaponDescriptor {
        let mut descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 10.0,
            "range": 64.0,
            "primary": { "trigger": "hold", "recoveryMs": 100.0, "steps": [{ "kind": "shot" }] },
            "resolution": "hitscan",
        }))
        .unwrap();
        assert_eq!(descriptor.resolution, ResolutionMode::Hitscan);
        descriptor.ammo = ammo;
        descriptor.heat = heat;
        descriptor
    }

    fn heat_tuning(overheat_at: f32) -> HeatResource {
        HeatResource {
            per_shot: 10.0,
            overheat_at,
            cool_per_second: 50.0,
            cool_delay_ms: 200.0,
            overheat_behavior: OverheatBehavior::Lockout,
        }
    }

    fn mag_ammo() -> AmmoResource {
        AmmoResource::with_magazine("shells", 12, 24)
    }

    fn direct_ammo() -> AmmoResource {
        AmmoResource::direct("plasma", 5)
    }

    #[test]
    fn weapon_heat_spawns_cold_unlatched_with_zero_idle() {
        let component =
            WeaponComponent::from_descriptor(&descriptor(None, Some(heat_tuning(100.0))));
        assert_eq!(
            component.heat,
            Some(WeaponHeat {
                tuning: heat_tuning(100.0),
                heat: 0.0,
                overheated: false,
                idle_ms: 0.0,
            })
        );
        assert_eq!(component.feed_kind(), WeaponFeedKind::Heat);
    }

    #[test]
    fn weapon_feed_construction_and_reload_cover_all_four_feeds() {
        let variants = [
            (None, None, WeaponFeedKind::None),
            (Some(mag_ammo()), None, WeaponFeedKind::Magazine),
            (Some(direct_ammo()), None, WeaponFeedKind::Direct),
            (None, Some(heat_tuning(100.0)), WeaponFeedKind::Heat),
        ];
        for (from_ammo, from_heat, from_kind) in &variants {
            let component =
                WeaponComponent::from_descriptor(&descriptor(from_ammo.clone(), *from_heat));
            assert_eq!(component.feed_kind(), *from_kind);
            for (to_ammo, to_heat, to_kind) in &variants {
                let mut reloaded = component.clone();
                reloaded.refresh_from_descriptor(&descriptor(to_ammo.clone(), *to_heat));
                assert_eq!(reloaded.feed_kind(), *to_kind);
            }
        }
    }

    #[test]
    fn weapon_heat_same_kind_reload_clamps_heat_and_keeps_the_latch() {
        let mut component =
            WeaponComponent::from_descriptor(&descriptor(None, Some(heat_tuning(100.0))));
        let heat = component.heat.as_mut().unwrap();
        heat.heat = 90.0;
        heat.overheated = true;
        heat.idle_ms = 75.0;

        component.refresh_from_descriptor(&descriptor(None, Some(heat_tuning(60.0))));

        let heat = component.heat.unwrap();
        assert_eq!(heat.tuning, heat_tuning(60.0));
        assert!((heat.heat - 60.0).abs() < f32::EPSILON);
        assert!(heat.overheated, "a reload must not end a lockout");
        assert!((heat.idle_ms - 75.0).abs() < f32::EPSILON);
    }

    #[test]
    fn reload_from_heat_or_direct_into_magazine_loads_a_full_magazine() {
        for (from_ammo, from_heat) in [
            (None, Some(heat_tuning(100.0))),
            (Some(direct_ammo()), None),
        ] {
            let mut component = WeaponComponent::from_descriptor(&descriptor(from_ammo, from_heat));
            assert_eq!(component.magazine, 0);
            component.refresh_from_descriptor(&descriptor(Some(mag_ammo()), None));
            assert_eq!(component.magazine, 12);
        }

        // Magazine to magazine keeps the live, partly spent magazine.
        let mut component = WeaponComponent::from_descriptor(&descriptor(Some(mag_ammo()), None));
        component.magazine = 5;
        component.refresh_from_descriptor(&descriptor(Some(mag_ammo()), None));
        assert_eq!(component.magazine, 5);
    }
}
