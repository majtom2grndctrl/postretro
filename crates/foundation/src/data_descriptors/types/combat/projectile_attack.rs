// Shared load/runtime resolution of projectile-only NPC attacks.
// See: context/lib/entity_model.md §7c (Equipment and switching)

use super::{ProjectileDescriptor, ResolutionMode, WeaponDescriptor};

/// A fireable attack's effective mode and projectile. No mode index means the
/// weapon has no modes, rather than that mode resolution failed.
pub struct ResolvedProjectileMode<'a> {
    pub index: Option<u8>,
    pub projectile: &'a ProjectileDescriptor,
}

impl WeaponDescriptor {
    /// Resolve the attack's named mode, else the weapon's default. NPC policy
    /// permits only effective projectile resolution with an actual projectile;
    /// load validation and AI binding share this rule.
    pub fn resolve_projectile_attack_mode(
        &self,
        requested: Option<&str>,
    ) -> Option<ResolvedProjectileMode<'_>> {
        let index = match requested {
            Some(name) => Some(self.mode_index(name)?),
            None => self.default_mode_index(),
        };
        let mode = index.and_then(|index| self.modes.get(usize::from(index)));
        let resolution = mode.map_or(self.resolution, |mode| {
            mode.resolution_over(self.resolution)
        });
        if resolution != ResolutionMode::Projectile {
            return None;
        }
        let projectile = mode
            .and_then(|mode| mode.projectile.as_ref())
            .or(self.projectile.as_ref())?;
        Some(ResolvedProjectileMode { index, projectile })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn weapon() -> WeaponDescriptor {
        serde_json::from_value(json!({
            "damage": 10.0, "range": 20.0, "resolution": "hitscan",
            "primary": {"trigger": "press", "recoveryMs": 100.0, "steps": [{"kind": "shot"}]},
        }))
        .unwrap()
    }

    fn projectile(speed: f32) -> ProjectileDescriptor {
        serde_json::from_value(json!({"speed": speed, "radius": 0.1, "lifetimeMs": 1000.0,
            "visual": {"body": {"kind": "sprite", "sprite": "fx/bolt.png"}}}))
        .unwrap()
    }

    #[test]
    fn projectile_attack_mode_resolves_fireability_per_attack_and_default() {
        let mut weapon = weapon();
        weapon.modes = serde_json::from_value(json!([
            {"name": "semi", "label": "SEMI"},
            {"name": "bolt", "label": "BOLT", "projectile": projectile(40.0)},
        ]))
        .unwrap();
        assert!(weapon.resolve_projectile_attack_mode(None).is_none());
        assert!(
            weapon
                .resolve_projectile_attack_mode(Some("semi"))
                .is_none()
        );
        assert!(
            weapon
                .resolve_projectile_attack_mode(Some("missing"))
                .is_none()
        );
        let bolt = weapon.resolve_projectile_attack_mode(Some("bolt")).unwrap();
        assert_eq!(bolt.index, Some(1));
        assert_eq!(bolt.projectile.speed, 40.0);
        weapon.default_mode = Some("bolt".into());
        assert_eq!(
            weapon.resolve_projectile_attack_mode(None).unwrap().index,
            Some(1)
        );

        weapon.resolution = ResolutionMode::Projectile;
        weapon.projectile = Some(projectile(60.0));
        assert_eq!(
            weapon
                .resolve_projectile_attack_mode(Some("semi"))
                .unwrap()
                .projectile
                .speed,
            60.0
        );
        assert_eq!(
            weapon
                .resolve_projectile_attack_mode(Some("bolt"))
                .unwrap()
                .projectile
                .speed,
            40.0
        );
    }

    #[test]
    fn projectile_attack_mode_without_modes_requires_projectile_resolution_and_body() {
        let mut weapon = weapon();
        assert!(weapon.resolve_projectile_attack_mode(None).is_none());
        weapon.resolution = ResolutionMode::Projectile;
        assert!(weapon.resolve_projectile_attack_mode(None).is_none());
        weapon.projectile = Some(projectile(30.0));
        let resolved = weapon.resolve_projectile_attack_mode(None).unwrap();
        assert_eq!(resolved.index, None);
        assert_eq!(resolved.projectile.speed, 30.0);
        assert!(
            weapon
                .resolve_projectile_attack_mode(Some("missing"))
                .is_none()
        );
    }
}
