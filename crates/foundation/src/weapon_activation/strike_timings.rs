//! Resolved strike timing: one row per strike of every weapon a mod commits.
//! Weapons run on these numbers and the run dump prints them.
//! See: context/lib/entity_model.md §Components (Weapon activations)
use std::sync::Arc;

use super::{ActivationLane, CompiledActivation, StrikeTiming, WeaponActivationPrograms};
use crate::{
    ActivationStepDescriptor, AttackModeDescriptor, StrikeDescriptor, StrikeSpanMs,
    WeaponActivationDescriptor, WeaponDescriptor,
};

/// Where a strike's length and window came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrikeTimingSource {
    /// Its authored milliseconds; it names no clip.
    Ms,
}

impl StrikeTimingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ms => "ms",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StrikeTimingRow {
    /// Canonical name of the weapon, a strike attack's built-in one included.
    pub owner: Arc<str>,
    /// The mode whose own action lists the strike; `None` for the weapon's.
    pub mode: Option<Arc<str>>,
    pub lane: ActivationLane,
    pub step: u8,
    pub strike: Arc<str>,
    /// No chain on an action's last strike, where an authored one is unread.
    pub timing: StrikeTiming,
    pub clip: Option<Arc<str>>,
    pub source: StrikeTimingSource,
}

/// Every resolved row: weapons in the order added, and in each its own actions,
/// then its modes'.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StrikeTimings {
    rows: Vec<StrikeTimingRow>,
}

impl StrikeTimings {
    pub fn rows(&self) -> &[StrikeTimingRow] {
        &self.rows
    }

    /// Resolve every strike of the weapon named `owner`.
    pub fn add_weapon(&mut self, owner: &str, weapon: &WeaponDescriptor) {
        let owner: Arc<str> = owner.into();
        let own = [Some(&weapon.primary), weapon.secondary.as_ref()];
        self.add_actions(&owner, None, own);
        for mode in &weapon.modes {
            let name = Arc::from(mode.name.as_str());
            let own = [mode.primary.as_ref(), mode.secondary.as_ref()];
            self.add_actions(&owner, Some(&name), own);
        }
    }

    fn add_actions(
        &mut self,
        owner: &Arc<str>,
        mode: Option<&Arc<str>>,
        [primary, secondary]: [Option<&WeaponActivationDescriptor>; 2],
    ) {
        for (lane, action) in [
            (ActivationLane::Primary, primary),
            (ActivationLane::Secondary, secondary),
        ] {
            let steps = action.map_or(&[][..], |action| &action.steps);
            for (index, step) in steps.iter().enumerate() {
                let ActivationStepDescriptor::Strike(strike) = step else {
                    continue;
                };
                let Ok(step) = u8::try_from(index) else {
                    break;
                };
                self.rows.push(StrikeTimingRow {
                    owner: owner.clone(),
                    mode: mode.cloned(),
                    lane,
                    step,
                    strike: Arc::from(strike.name.as_str()),
                    timing: StrikeTiming::authored(strike, index + 1 == steps.len()),
                    clip: None,
                    source: StrikeTimingSource::Ms,
                });
            }
        }
    }

    fn timing(
        &self,
        owner: &str,
        mode: Option<&str>,
        lane: ActivationLane,
        step: usize,
    ) -> Option<StrikeTiming> {
        self.rows
            .iter()
            .find(|row| {
                row.lane == lane
                    && usize::from(row.step) == step
                    && row.mode.as_deref() == mode
                    && *row.owner == *owner
            })
            .map(|row| row.timing)
    }

    fn retime(
        &self,
        owner: &str,
        mode: Option<&str>,
        lane: ActivationLane,
        program: &mut Arc<CompiledActivation>,
    ) -> bool {
        let moved = |(step, now): (usize, StrikeTiming)| {
            self.timing(owner, mode, lane, step)
                .filter(|resolved| *resolved != now)
                .map(|resolved| (step, resolved))
        };
        let moved: Vec<_> = program
            .strikes
            .iter()
            .map(|strike| strike.timing)
            .enumerate()
            .filter_map(moved)
            .collect();
        if moved.is_empty() {
            return false;
        }
        let strikes = Arc::make_mut(&mut Arc::make_mut(program).strikes);
        for (step, resolved) in moved {
            strikes[step].timing = resolved;
        }
        true
    }
}

impl WeaponActivationPrograms {
    /// Time every strike by its row in `table`, for the weapon named `owner`
    /// and its listed modes in order. Returns whether any changed. A weapon
    /// with no rows keeps its authored numbers.
    pub fn time_strikes<'a>(
        &mut self,
        table: &Arc<StrikeTimings>,
        owner: &str,
        modes: impl Iterator<Item = &'a str>,
    ) -> bool {
        if self
            .timed_from
            .as_ref()
            .is_some_and(|timed| Arc::ptr_eq(timed, table))
        {
            return false;
        }
        self.timed_from = Some(Arc::clone(table));
        if !self.runs_strikes() || !table.rows.iter().any(|row| *row.owner == *owner) {
            return false;
        }
        let mut changed = false;
        let mut time = |mode, lane, program: Option<&mut Arc<CompiledActivation>>| {
            if let Some(program) = program {
                changed |= table.retime(owner, mode, lane, program);
            }
        };
        time(None, ActivationLane::Primary, self.primary.as_mut());
        time(None, ActivationLane::Secondary, self.secondary.as_mut());
        for (name, own) in modes.zip(Arc::make_mut(&mut self.modes)) {
            let lanes = [
                (ActivationLane::Primary, &mut own.primary),
                (ActivationLane::Secondary, &mut own.secondary),
            ];
            for (lane, program) in lanes {
                let program = program.as_mut().and_then(Option::as_mut);
                time(Some(name), lane, program);
            }
        }
        changed
    }

    /// Write the numbers each strike runs on into the actions it compiled from,
    /// so a peer that installs them needs no clip.
    pub fn write_timings(
        &self,
        primary: &mut WeaponActivationDescriptor,
        secondary: Option<&mut WeaponActivationDescriptor>,
        modes: &mut [AttackModeDescriptor],
    ) {
        write_action(self.primary.as_deref(), Some(primary));
        write_action(self.secondary.as_deref(), secondary);
        for (own, mode) in self.modes.iter().zip(modes) {
            let program = |lane: &Option<Option<Arc<CompiledActivation>>>| lane.clone().flatten();
            write_action(program(&own.primary).as_deref(), mode.primary.as_mut());
            write_action(program(&own.secondary).as_deref(), mode.secondary.as_mut());
        }
    }
}

fn write_action(
    program: Option<&CompiledActivation>,
    action: Option<&mut WeaponActivationDescriptor>,
) {
    let (Some(program), Some(action)) = (program, action) else {
        return;
    };
    let steps = action.steps.iter_mut().filter_map(|step| match step {
        ActivationStepDescriptor::Strike(strike) => Some(strike),
        _ => None,
    });
    for (compiled, strike) in program.strikes.iter().zip(steps) {
        let (start_ms, end_ms) = compiled.timing.window_ms;
        strike.swing_ms = Some(compiled.timing.swing_ms);
        strike.window = Some(StrikeSpanMs { start_ms, end_ms });
    }
}

impl StrikeTiming {
    /// The timing `strike` authors in milliseconds. `last`: nothing follows it,
    /// so its chain is unread.
    pub(super) fn authored(strike: &StrikeDescriptor, last: bool) -> Self {
        let window = strike.window_or_start();
        Self {
            swing_ms: strike.swing_or_window_ms(),
            window_ms: (window.start_ms, window.end_ms),
            chain_ms: strike
                .chain
                .filter(|_| !last)
                .map(|chain| (chain.start_ms, chain.end_ms)),
        }
    }
}
