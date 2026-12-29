//! Resolved strike timing: one row per strike of every weapon a mod commits.
//! Players' weapons run on these numbers and the run dump prints them.
//! See: context/lib/entity_model.md §Components (Weapon activations)
use std::sync::Arc;

use super::{
    ActivationLane, CompiledActivation, StrikeClip, StrikeTiming, StrikeTimingSource,
    WeaponActivationPrograms, whole_ms,
};
use crate::{
    ActivationStepDescriptor, AttackModeDescriptor, StrikeSpanMs, WeaponActivationDescriptor,
    WeaponDescriptor,
};

/// A viewmodel's clips, by name.
pub type ViewClips<'a> = &'a dyn Fn(&str) -> Option<StrikeClip>;

#[derive(Debug, Clone, PartialEq)]
pub struct StrikeTimingRow {
    /// Canonical name of the weapon, a strike attack's built-in one included.
    pub owner: Arc<str>,
    /// The mode whose own action lists the strike; `None` for the weapon's.
    pub mode: Option<Arc<str>>,
    pub lane: ActivationLane,
    /// Its place in the action; on an attack that swings at several clip
    /// moments, the moment's in clip order.
    pub step: u8,
    pub strike: Arc<str>,
    /// No chain on an action's last strike, where an authored one is unread.
    pub timing: StrikeTiming,
    /// The view clip it names on a weapon that has a view, resolved or not; for
    /// an attack, the release clip whose span times it.
    pub clip: Option<Arc<str>>,
    pub source: StrikeTimingSource,
}

/// One clip moment an NPC's attack swings at, at the rate its state plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackMoment<'a> {
    pub event: &'a str,
    pub clip: &'a str,
    /// How long its event holds the window open; `None` for one with no length.
    pub span_ms: Option<u32>,
    /// Seconds from it to the attack's next moment in one pass of the clip,
    /// which ends its window.
    pub next: Option<f64>,
    /// Seconds from the last moment to the first of the next pass, which ends it
    /// too. `None` for any other moment, or a clip that plays one pass.
    pub next_pass: Option<f64>,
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

    /// Resolve every strike of the weapon named `owner`. `view` finds a clip of
    /// its viewmodel by name; a weapon with no viewmodel reads none.
    pub fn add_weapon(&mut self, owner: &str, weapon: &WeaponDescriptor, view: ViewClips<'_>) {
        let view = weapon.viewmodel.as_ref().map(|_| view);
        let owner: Arc<str> = owner.into();
        let own = [Some(&weapon.primary), weapon.secondary.as_ref()];
        self.add_actions(&owner, None, own, view);
        for mode in &weapon.modes {
            let name = Arc::from(mode.name.as_str());
            let own = [mode.primary.as_ref(), mode.secondary.as_ref()];
            self.add_actions(&owner, Some(&name), own, view);
        }
    }

    /// List the strike of an NPC's attack, whose built-in weapon is `weapon`: a
    /// row for each of `moments`, the clip moments it swings at in clip order,
    /// or one with none. A moment's span times its swing, and the next moment
    /// cuts it. A repeating attack's rows are its last pass's.
    pub fn add_attack(
        &mut self,
        owner: &str,
        weapon: &WeaponDescriptor,
        moments: &[AttackMoment<'_>],
    ) {
        let owner = owner.into();
        if moments.is_empty() {
            self.add_actions(&owner, None, [Some(&weapon.primary), None], None);
        }
        for (step, moment) in (0..).zip(moments) {
            let first = self.rows.len();
            self.add_actions(&owner, None, [Some(&weapon.primary), None], None);
            for row in &mut self.rows[first..] {
                row.step = step;
                if let Some(span_ms) = moment.span_ms {
                    row.timing = StrikeTiming::open_for(span_ms);
                    row.clip = Some(moment.clip.into());
                    row.source = StrikeTimingSource::Clip;
                }
                if let Some(next) = moment.next {
                    row.timing = row.timing.cut_at(whole_ms(next));
                }
            }
        }
    }

    fn add_actions(
        &mut self,
        owner: &Arc<str>,
        mode: Option<&Arc<str>>,
        [primary, secondary]: [Option<&WeaponActivationDescriptor>; 2],
        view: Option<ViewClips<'_>>,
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
                let last = index + 1 == steps.len();
                let named = view.zip(strike.view.as_ref());
                let (timing, source) = match named {
                    Some((view, entry)) => StrikeTiming::with_clip(strike, last, view(&entry.clip)),
                    None => (StrikeTiming::authored(strike, last), StrikeTimingSource::Ms),
                };
                self.rows.push(StrikeTimingRow {
                    owner: owner.clone(),
                    mode: mode.cloned(),
                    lane,
                    step,
                    strike: Arc::from(strike.name.as_str()),
                    timing,
                    clip: named.map(|(_, entry)| entry.clip.as_str().into()),
                    source,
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
