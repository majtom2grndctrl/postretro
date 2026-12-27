// One view's clips of one weapon, resolved: what its `clips` name, each strike's own,
// and the pose of each mode.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::convert::Infallible;

use postretro_foundation::{
    ActivationAction, ActivationStepDescriptor, AttackModeClips, StrikeDescriptor,
    WeaponActivationDescriptor, WeaponClipSet, WeaponDescriptor,
};

use super::plays::{Plays, StrikeRef};

/// Where a weapon authors one view's entries, `E` being that view's shape.
pub(super) struct Entries<'a, E> {
    pub(super) clips: Option<&'a WeaponClipSet<E>>,
    pub(super) of_strike: fn(&StrikeDescriptor) -> Option<&E>,
    pub(super) of_mode: fn(&AttackModeClips) -> Option<&E>,
}

#[derive(Debug, Clone)]
pub(super) struct WeaponLinks<T> {
    clips: WeaponClipSet<T>,
    strikes: LaneStrikes<T>,
    /// In the weapon's own order.
    modes: Vec<ModeLinks<T>>,
}

/// The strikes of each action that is authored.
#[derive(Debug, Clone)]
struct LaneStrikes<T> {
    primary: Option<Vec<Option<T>>>,
    secondary: Option<Vec<Option<T>>>,
}

#[derive(Debug, Clone)]
struct ModeLinks<T> {
    idle: Option<T>,
    strikes: LaneStrikes<T>,
}

impl<T> Default for WeaponLinks<T> {
    fn default() -> Self {
        Self {
            clips: WeaponClipSet::default(),
            strikes: LaneStrikes {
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
        let mut strikes_of = |action: &WeaponActivationDescriptor| {
            action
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
                .collect()
        };
        // stat-seam: each action's strikes, the weapon's own beside every mode's.
        let strikes = LaneStrikes {
            primary: Some(strikes_of(&weapon.primary)),
            secondary: weapon.secondary.as_ref().map(&mut strikes_of),
        };
        let modes = weapon
            .modes
            .iter()
            .map(|mode| {
                (
                    mode,
                    LaneStrikes {
                        primary: mode.primary.as_ref().map(&mut strikes_of),
                        secondary: mode.secondary.as_ref().map(&mut strikes_of),
                    },
                )
            })
            .collect::<Vec<_>>();
        let modes = modes
            .into_iter()
            .map(|(mode, strikes)| {
                let pose = mode.clips.as_ref().and_then(entries.of_mode);
                ModeLinks {
                    idle: pose.and_then(|entry| {
                        resolve(entry, &format!("mode `{}` clips.{view}.idle", mode.name))
                    }),
                    strikes,
                }
            })
            .collect();
        Self {
            clips,
            strikes,
            modes,
        }
    }

    /// What shows `plays`. A mode the weapon does not list, like a pose or an action its
    /// mode does not set, plays the weapon's own.
    pub(super) fn get(&self, plays: Plays) -> Option<&T> {
        let mode = |mode: Option<u8>| self.modes.get(usize::from(mode?));
        match plays {
            Plays::Idle(applied) => mode(applied)
                .and_then(|mode| mode.idle.as_ref())
                .or(self.clips.idle.as_ref()),
            Plays::Strike(strike) => {
                let own = mode(strike.mode).and_then(|mode| mode.strikes.get(strike));
                let clips = own.or_else(|| self.strikes.get(strike))?;
                clips.get(usize::from(strike.index))?.as_ref()
            }
            _ => self.clips.get(plays.weapon_clip()?),
        }
    }
}

impl<T> LaneStrikes<T> {
    fn get(&self, strike: StrikeRef) -> Option<&Vec<Option<T>>> {
        match strike.action {
            ActivationAction::Primary => self.primary.as_ref(),
            ActivationAction::Secondary => self.secondary.as_ref(),
        }
    }
}
