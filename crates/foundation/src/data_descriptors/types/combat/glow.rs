// Where a glow may sit on a weapon and its projectiles, and how a projectile's
// glow stays out of everything peers must agree on.
// See: context/lib/scripting.md §7 · context/lib/networking.md

use super::{
    ProjectileBodyVisual, ProjectileDescriptor, ProjectileLight, ProjectileVisual,
    WeaponDescriptor, WeaponResource,
};
use crate::data_descriptors::{DescriptorError, UnchargedGlow, WeaponGlowDescriptor};

const WEAPON_GLOW: &str = "components.weapon.glow";
/// Where a weapon's glow holds the one its charge builds on.
const WEAPON_GLOW_IDLE: &str = "components.weapon.glow.idle";

impl ProjectileBodyVisual {
    /// The glow a `model` body declares.
    pub fn glow(&self) -> Option<&crate::GlowDescriptor> {
        match self {
            Self::Sprite { .. } => None,
            Self::Model { glow, .. } => glow.as_ref(),
        }
    }
}

impl ProjectileDescriptor {
    /// Drop the body's glow and the light's `followGlow`, which each peer
    /// reads from its own descriptor.
    pub fn strip_glow(&mut self) {
        if let ProjectileBodyVisual::Model { glow, .. } = &mut self.visual.body {
            *glow = None;
        }
        if let Some(light) = &mut self.visual.light {
            light.follow_glow = false;
        }
    }

    /// Take `local`'s glow, and its `followGlow`, onto a host-tuned projectile
    /// wherever this one has the body and light to hold them. A descriptor
    /// this leaves behind always passes validation.
    pub fn keep_local_glow(&mut self, local: Option<&Self>) {
        self.strip_glow();
        let Some(local) = local else {
            return;
        };
        let ProjectileBodyVisual::Model { glow, .. } = &mut self.visual.body else {
            return;
        };
        *glow = local.visual.body.glow().cloned();
        if glow.is_some()
            && let Some(light) = &mut self.visual.light
        {
            light.follow_glow = local
                .visual
                .light
                .as_ref()
                .is_some_and(|light| light.follow_glow);
        }
    }

    /// Whether `other` shows the same visual, glow and `followGlow` aside.
    fn same_visual_but_glow(&self, other: &Self) -> bool {
        // Exhaustive, so a new field joins the compare.
        let ProjectileVisual {
            body,
            trail,
            light,
            impact_light,
        } = &other.visual;
        let same_body = match (&self.visual.body, body) {
            (
                ProjectileBodyVisual::Model { model: mine, .. },
                ProjectileBodyVisual::Model { model, glow: _ },
            ) => mine == model,
            (mine, body) => mine == body,
        };
        let same_light = match (&self.visual.light, light) {
            (Some(mine), Some(light)) => {
                let ProjectileLight {
                    color,
                    intensity,
                    falloff_range,
                    falloff_model,
                    follow_glow: _,
                } = light;
                mine.color == *color
                    && mine.intensity == *intensity
                    && mine.falloff_range == *falloff_range
                    && mine.falloff_model == *falloff_model
            }
            (mine, light) => mine.is_none() && light.is_none(),
        };
        same_body
            && same_light
            && self.visual.trail == *trail
            && self.visual.impact_light == *impact_light
    }

    /// Whether `other` is this projectile, glow and `followGlow` aside.
    pub fn same_but_glow(&self, other: &Self) -> bool {
        self.ghost == other.ghost && self.same_but_glow_and_ghost(other)
    }

    /// Whether `other` is this projectile, aside from what each peer resolves
    /// itself: glow, `followGlow` and the `ghost` opt-in. Compared in place: an
    /// unchanged tuning row allocates nothing.
    pub fn same_but_glow_and_ghost(&self, other: &Self) -> bool {
        // Exhaustive, so a new field joins the compare.
        let Self {
            speed,
            radius,
            lifetime_ms,
            visual: _,
            ghost: _,
        } = other;
        self.speed == *speed
            && self.radius == *radius
            && self.lifetime_ms == *lifetime_ms
            && self.same_visual_but_glow(other)
    }

    /// `path` names this projectile.
    fn validate_follow_glow(&self, path: &str) -> Result<(), DescriptorError> {
        let follows = self
            .visual
            .light
            .as_ref()
            .is_some_and(|light| light.follow_glow);
        if follows && self.visual.body.glow().is_none() {
            return Err(DescriptorError::InvalidShape {
                reason: format!(
                    "`{path}.visual.light.followGlow` needs a glow to follow: give the projectile a `model` body with `{path}.visual.body.glow`"
                ),
            });
        }
        Ok(())
    }
}

impl WeaponDescriptor {
    /// Whether any lane of the weapon, or of a mode it lists, builds charge.
    fn charges(&self) -> bool {
        let lanes = self.modes.iter().flat_map(|mode| {
            [&mode.primary, &mode.secondary]
                .into_iter()
                .filter_map(Option::as_ref)
        });
        std::iter::once(&self.primary)
            .chain(&self.secondary)
            .chain(lanes)
            .any(|lane| lane.charge.is_some())
    }

    /// `glow`, and the glow a charge builds on, each need the state they follow.
    fn validate_glow_state(&self, glow: &WeaponGlowDescriptor) -> Result<(), DescriptorError> {
        let refuse = |path: &str, missing: &str| {
            Err(DescriptorError::InvalidShape {
                reason: format!("`{path}` is {missing}"),
            })
        };
        let path = match glow.full {
            Some(_) if !self.charges() => {
                return refuse(
                    WEAPON_GLOW,
                    "`glow.byCharge`, which needs `charge` on a `primary` or `secondary` of the weapon or of one of its `modes`",
                );
            }
            Some(_) => WEAPON_GLOW_IDLE,
            None => WEAPON_GLOW,
        };
        let heats = matches!(self.resource, Some(WeaponResource::Heat(_)));
        match glow.uncharged {
            UnchargedGlow::ByHeat { .. } if !heats => refuse(
                path,
                "`glow.byHeat`, which needs a `heat` resource in `components.weapon.resource`, or `visualHeat` in the glow for a weapon without one",
            ),
            UnchargedGlow::ByVisualHeat { .. } if heats => refuse(
                path,
                "`glow.byHeat` with `visualHeat`, which is for a weapon without a `heat` resource; remove `visualHeat` to follow the one in `components.weapon.resource`",
            ),
            UnchargedGlow::ByCell { .. }
                if !matches!(self.resource, Some(WeaponResource::Cell(_))) =>
            {
                refuse(
                    path,
                    "`glow.byCell`, which needs a `cell` resource in `components.weapon.resource`",
                )
            }
            _ => Ok(()),
        }
    }

    /// A state-driven glow needs the state it follows, and a projectile light
    /// that follows a glow needs a body that has one.
    pub(super) fn validate_glow(&self) -> Result<(), DescriptorError> {
        if let Some(glow) = &self.glow {
            self.validate_glow_state(glow)?;
        }
        if let Some(projectile) = &self.projectile {
            projectile.validate_follow_glow("components.weapon.projectile")?;
        }
        for (index, mode) in self.modes.iter().enumerate() {
            if let Some(projectile) = &mode.projectile {
                projectile.validate_follow_glow(&format!(
                    "components.weapon.modes[{index}].projectile"
                ))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "glow_tests.rs"]
mod tests;
