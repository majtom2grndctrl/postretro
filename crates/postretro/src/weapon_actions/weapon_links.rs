// One view's clips of one weapon, resolved: what its `clips` name, each charge's and
// strike's own, and the pose of each mode.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::convert::Infallible;

use postretro_foundation::{
    ActivationAction, ActivationCharge, ActivationStepDescriptor, AttackModeClips,
    StrikeDescriptor, WeaponActivationDescriptor, WeaponClipSet, WeaponDescriptor,
};

use super::plays::Plays;

/// Where a weapon authors one view's entries, `E` being that view's shape.
pub(super) struct Entries<'a, E> {
    pub(super) clips: Option<&'a WeaponClipSet<E>>,
    pub(super) of_charge: fn(&ActivationCharge) -> Option<&E>,
    pub(super) of_strike: fn(&StrikeDescriptor) -> Option<&E>,
    pub(super) of_mode: fn(&AttackModeClips) -> Option<&E>,
}

#[derive(Debug, Clone)]
pub(super) struct WeaponLinks<T> {
    clips: WeaponClipSet<T>,
    actions: Actions<T>,
    /// In the weapon's own order.
    modes: Vec<ModeLinks<T>>,
}

/// Each action that is authored.
#[derive(Debug, Clone)]
struct Actions<T> {
    primary: Option<ActionLinks<T>>,
    secondary: Option<ActionLinks<T>>,
}

#[derive(Debug, Clone)]
struct ActionLinks<T> {
    charge: Option<T>,
    /// One for each strike it lists.
    strikes: Vec<Option<T>>,
}

#[derive(Debug, Clone)]
struct ModeLinks<T> {
    idle: Option<T>,
    actions: Actions<T>,
}

impl<T> Default for WeaponLinks<T> {
    fn default() -> Self {
        Self {
            clips: WeaponClipSet::default(),
            actions: Actions {
                primary: None,
                secondary: None,
            },
            modes: Vec::new(),
        }
    }
}

impl<T> WeaponLinks<T> {
    /// Resolve every entry of `weapon` through `resolve`, which is given the entry and
    /// what a warning calls it.
    pub(super) fn of<E>(
        weapon: &WeaponDescriptor,
        entries: &Entries<'_, E>,
        view: &str,
        mut resolve: impl FnMut(&E, &str) -> Option<T>,
    ) -> Self {
        let clips = WeaponClipSet::try_from_entries(|action| {
            let entry = entries.clips.and_then(|clips| clips.get(action));
            Ok::<_, Infallible>(
                entry.and_then(|entry| resolve(entry, &format!("clips.{view}.{}", action.key()))),
            )
        });
        let clips = match clips {
            Ok(clips) => clips,
            Err(never) => match never {},
        };
        let mut action_of = |action: &WeaponActivationDescriptor, at: String| ActionLinks {
            charge: (action.charge.as_ref().and_then(entries.of_charge))
                .and_then(|entry| resolve(entry, &format!("{at}.charge.{view}"))),
            strikes: action
                .steps
                .iter()
                .filter_map(|step| match step {
                    ActivationStepDescriptor::Strike(strike) => Some(strike),
                    _ => None,
                })
                .map(|strike| {
                    let entry = (entries.of_strike)(strike)?;
                    resolve(entry, &format!("strike `{}` {view}", strike.name))
                })
                .collect(),
        };
        let mut actions_of = |primary: Option<&WeaponActivationDescriptor>,
                              secondary: Option<&WeaponActivationDescriptor>,
                              of: &str| Actions {
            primary: primary.map(|action| action_of(action, format!("{of}primary"))),
            secondary: secondary.map(|action| action_of(action, format!("{of}secondary"))),
        };
        // stat-seam: each action's clips, the weapon's own beside every mode's.
        let actions = actions_of(Some(&weapon.primary), weapon.secondary.as_ref(), "");
        let of_modes = weapon
            .modes
            .iter()
            .map(|mode| {
                let of = format!("mode `{}` ", mode.name);
                actions_of(mode.primary.as_ref(), mode.secondary.as_ref(), &of)
            })
            .collect::<Vec<_>>();
        let modes = weapon
            .modes
            .iter()
            .zip(of_modes)
            .map(|(mode, actions)| {
                let pose = mode.clips.as_ref().and_then(entries.of_mode);
                ModeLinks {
                    idle: pose.and_then(|entry| {
                        resolve(entry, &format!("mode `{}` clips.{view}.idle", mode.name))
                    }),
                    actions,
                }
            })
            .collect();
        Self {
            clips,
            actions,
            modes,
        }
    }

    /// What shows `plays`. A mode the weapon does not list, like a pose or an action its
    /// mode does not set, plays the weapon's own.
    pub(super) fn get(&self, plays: Plays) -> Option<&T> {
        match plays {
            Plays::Idle(applied) => self
                .mode(applied)
                .and_then(|mode| mode.idle.as_ref())
                .or(self.clips.idle.as_ref()),
            Plays::Charge(charge) => self.action(charge.action, charge.mode)?.charge.as_ref(),
            Plays::Strike(strike) => {
                let strikes = &self.action(strike.action, strike.mode)?.strikes;
                strikes.get(usize::from(strike.index))?.as_ref()
            }
            _ => self.clips.get(plays.weapon_clip()?),
        }
    }

    fn mode(&self, mode: Option<u8>) -> Option<&ModeLinks<T>> {
        self.modes.get(usize::from(mode?))
    }

    fn action(&self, action: ActivationAction, mode: Option<u8>) -> Option<&ActionLinks<T>> {
        let own = self.mode(mode).and_then(|mode| mode.actions.get(action));
        own.or_else(|| self.actions.get(action))
    }
}

impl<T> Actions<T> {
    fn get(&self, action: ActivationAction) -> Option<&ActionLinks<T>> {
        match action {
            ActivationAction::Primary => self.primary.as_ref(),
            ActivationAction::Secondary => self.secondary.as_ref(),
        }
    }
}
