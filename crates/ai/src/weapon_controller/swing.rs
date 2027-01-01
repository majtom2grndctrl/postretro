// One weapon's swing: the clip moments that start it, the charge a carried weapon
// holds first, and the windows a run finds open.
// See: context/lib/entity_model.md §7c

use postretro_foundation::{
    ActivationCursor, ActivationSounds, DeclaredStrike, MAX_CLIP_MOMENTS, ResolutionMode,
    StrikeTiming,
};

use super::*;
use crate::apply::commit::AttackCooldown;
use crate::weapon::execution::{
    NpcSwingStart, ResolvedActivationShot, action_program, advance_npc_swing,
};

/// One attack's swing, as compute proposed it.
pub(crate) struct SwingRequest {
    pub attack_name: String,
    /// The melee weapon it swings and that weapon's mode; `None` swings the
    /// attack's own strike.
    pub carried: Option<(String, Option<u8>)>,
    /// Proposed on its clip moment, where only the turn, the cooldown and the
    /// surface hold gate it.
    pub clip_moment: bool,
    /// The entry of the activity it swings in (`ClipClock::entry`).
    pub entry: u32,
    /// The swings it starts, in order: one for each clip moment the run reached,
    /// each closing the window of the one before. Never empty.
    pub moments: Vec<SwingMoment>,
    /// The attack speed its activity latched, which divides its window and its
    /// recovery.
    pub speed_thousandths: u16,
    /// Its entry swings at more than one moment, all on one recovery.
    pub several_moments: bool,
    /// An earlier moment of this entry already swung: no recovery gates it.
    pub later_moment: bool,
    /// The pass whose first swing last started the attack's cooldown.
    pub cooldown_pass: Option<u32>,
    /// No surface that passes sight stops the blow.
    pub shot_line_clear: bool,
}

/// When one swing of a request starts, and for how long.
#[derive(Clone, Copy)]
pub(crate) struct SwingMoment {
    /// Ticks before this one it starts on, inside the run that reached it.
    pub ago_ticks: u32,
    /// Milliseconds its moment's span keeps the window open at speed 1.
    pub span_ms: Option<u32>,
    /// The pass of the clip its moment belongs to; `None` when no clip times it.
    pub pass: Option<u32>,
}

impl SwingMoment {
    /// A swing no clip times.
    pub(crate) const NOW: Self = Self {
        ago_ticks: 0,
        span_ms: None,
        pass: None,
    };
}

/// A swing that started this run, whether or not it hits.
pub(crate) struct StartedSwing {
    pub attack_name: String,
    pub sounds: Arc<ActivationSounds>,
    pub action: Arc<WeaponActivationDescriptor>,
    pub shot_id: ShotId,
    /// The descriptor name of the weapon swung.
    pub weapon: Arc<str>,
    /// The damage type its script names.
    pub damage_type: Option<String>,
    pub cooldown: AttackCooldown,
}

/// Most swings one weapon starts on one tick: as many as an attack may name
/// moments, and as many shot ordinals as a shot id holds.
const MAX_SAME_TICK_SWINGS: u8 = MAX_CLIP_MOMENTS as u8;

/// The actor's run a swing starts or continues in.
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub(super) tick: u32,
    /// How long one tick lasts.
    pub(super) tick_ms: f32,
    pub(super) actor: EntityId,
}

/// The press that began a swing, which its blow answers to: a charge lands the
/// blow on a later tick.
#[derive(Clone, Copy, Default)]
struct Press {
    /// The pass of the clip its moment belongs to; `None` when no clip timed it.
    pass: Option<u32>,
    /// It starts the attack's recovery; a later moment of one pass does not.
    starts_cooldown: bool,
    /// The entry that pressed it, which may be left before the blow lands.
    entry: u32,
}

/// What a weapon keeps of the swing it runs.
#[derive(Clone, Default)]
pub(super) struct Swing {
    /// Whom the attack was aimed at. The sweep hits whoever stands in it.
    pub(super) target: Option<EntityId>,
    press: Press,
    /// The strike this run found open, until the tick's sweep takes it.
    pub(super) open: Option<ResolvedActivationShot>,
    /// Strikes this run found open and a later moment of it then closed, in
    /// order, swept before `open`. Empty but on a run over several moments.
    pub(super) closed: Vec<ResolvedActivationShot>,
}

impl AiWeapon {
    pub(super) fn is_melee(&self) -> bool {
        self.descriptor.resolution == ResolutionMode::Melee
    }

    fn cursor(&self) -> Option<ActivationCursor> {
        self.component.state.activation_cursor()
    }

    pub(super) fn cut_swing(&mut self) {
        self.component.cancel_activation();
        self.attack_name = None;
        self.swing = Swing::default();
    }

    /// Whether a tick of the window has yet to run.
    pub(super) fn swing_open(&self) -> bool {
        let Some((cursor, strike)) = self
            .cursor()
            .and_then(|cursor| Some((cursor, cursor.strike?)))
        else {
            return false;
        };
        cursor.phase == ActivationPhase::Charging
            || self
                .component
                .last_activation_tick
                .is_none_or(|last| last.wrapping_sub(strike.base_tick) < strike.ticks.window_last)
    }

    /// Whether `request` would start on this weapon now.
    pub(super) fn takes(&self, request: &SwingRequest, later_moment: bool) -> bool {
        // A charge under way is this swing already: no request restarts it.
        if self
            .cursor()
            .is_some_and(|cursor| cursor.phase == ActivationPhase::Charging)
        {
            return false;
        }
        // The brain keeps each attack's own cooldown. A carried weapon recovers
        // on its own too, whichever attack swung it, and one attack's swing
        // never closes another's.
        let recovered = later_moment || self.component.cooldown_remaining_ms <= 0.0;
        let free =
            self.cursor().is_none() || self.attack_name.as_ref() == Some(&request.attack_name);
        request.carried.is_none() || (recovered && free)
    }

    /// Start every swing of `request` by `run`, each on the tick its moment fell
    /// on, closing the window the one before left open. A window closed inside
    /// this run is still swept once. Each moment meets the weapon as the blows
    /// before it leave it, so a long run starts what a run every tick does,
    /// except where a recovery from an earlier run ends inside this one: that is
    /// judged as of the run.
    pub(super) fn start_swings(
        &mut self,
        mut carrier_reserve: Option<&mut AmmoReserve>,
        request: &SwingRequest,
        target: Option<EntityId>,
        run: Run,
        started: &mut Vec<StartedSwing>,
    ) {
        let mut later_moment = request.later_moment;
        let mut cooldown_pass = request.cooldown_pass;
        let mut same_tick = 0;
        let mut previous = None;
        // What this run leaves of the recovery an earlier entry's blow began in
        // it, which a moment sooner after that blow meets more of.
        let mut recovering_ms = f32::NEG_INFINITY;
        for moment in &request.moments {
            let start = run.tick.wrapping_sub(moment.ago_ticks);
            // Windows and charges run up to the tick before this one's.
            if let Some(blow) =
                self.run_swing(carrier_reserve.as_deref_mut(), start.wrapping_sub(1), run)
            {
                let own =
                    blow.attack_name == request.attack_name && blow.cooldown.entry == request.entry;
                let last = blow.cooldown.spends_entry || !request.several_moments;
                if own {
                    cooldown_pass = blow.cooldown.pass_started().or(cooldown_pass);
                } else if blow.cooldown.starts {
                    recovering_ms = blow.cooldown.recovery_ms;
                }
                started.push(blow);
                if own && last {
                    // That blow was the entry's one strike.
                    return;
                }
                later_moment |= own;
            }
            let recovering = recovering_ms + moment.ago_ticks as f32 * run.tick_ms > 0.0;
            if (recovering && !later_moment) || !self.takes(request, later_moment) {
                continue;
            }
            // Shots that start on one tick are told apart by their ordinals.
            let ordinal = if previous == Some(start) {
                same_tick + 1
            } else {
                0
            };
            if ordinal >= MAX_SAME_TICK_SWINGS {
                continue;
            }
            let press = Press {
                pass: moment.pass,
                starts_cooldown: moment.pass.is_none() || cooldown_pass != moment.pass,
                entry: request.entry,
            };
            let Some(swing) = self.start_swing(
                carrier_reserve.as_deref_mut(),
                request,
                *moment,
                press,
                start,
                ordinal,
                run,
            ) else {
                continue;
            };
            (previous, same_tick) = (Some(start), ordinal);
            self.swing.target = target;
            if let Some(swing) = swing {
                cooldown_pass = swing.cooldown.pass_started().or(cooldown_pass);
                started.push(swing);
                later_moment = true;
            }
        }
    }

    /// Start one swing on `tick`. `None` when the weapon refuses it; the inner
    /// `None` is a charge, whose blow comes later.
    #[allow(clippy::too_many_arguments)]
    fn start_swing(
        &mut self,
        mut carrier_reserve: Option<&mut AmmoReserve>,
        request: &SwingRequest,
        moment: SwingMoment,
        press: Press,
        tick: u32,
        ordinal: u8,
        run: Run,
    ) -> Option<Option<StartedSwing>> {
        let checkpoint =
            WeaponActivationCheckpoint::capture(&self.component, carrier_reserve.as_deref());
        let recovering_ms = self.component.cooldown_remaining_ms;
        self.component.cancel_activation();
        self.component.cooldown_remaining_ms = 0.0;
        self.component.applied_mode = request.carried.as_ref().and_then(|(_, mode)| *mode);
        if ordinal > 0 {
            // The executor runs a weapon once a tick, and this is another swing.
            self.component.last_activation_tick = None;
        }
        let mut command = start_command(tick, run.actor);
        command.input.strike = DeclaredStrike {
            speed_thousandths: request.speed_thousandths,
            index: 0,
        };
        let start = NpcSwingStart {
            timing: moment.span_ms.map(StrikeTiming::open_for),
            ordinal,
        };
        let advanced = advance_npc_swing(
            &mut self.component,
            carrier_reserve.as_deref_mut(),
            command,
            start,
        );
        if advanced.initiated.is_none() || (advanced.shot.is_none() && self.cursor().is_none()) {
            checkpoint.restore(&mut self.component, carrier_reserve);
            return None;
        }
        self.attack_name = Some(request.attack_name.clone());
        self.swing.press = press;
        self.swing.closed.extend(self.swing.open.take());
        self.swing.open = advanced.open_strike;
        Some(match advanced.shot {
            Some(shot) => Some(self.started(shot, tick, recovering_ms, run)),
            None => {
                self.component.cooldown_remaining_ms = recovering_ms;
                None
            }
        })
    }

    /// Run a live swing through `tick`, inside `run`. One whose NPC sat out ticks
    /// catches up on them here, and leaves its open window to one sweep.
    pub(super) fn run_swing(
        &mut self,
        mut carrier_reserve: Option<&mut AmmoReserve>,
        tick: u32,
        run: Run,
    ) -> Option<StartedSwing> {
        let mut started = None;
        while let Some(cursor) = self.cursor() {
            let next = self
                .component
                .last_activation_tick
                .map_or(tick, |last| last.wrapping_add(1));
            if tick.wrapping_sub(next) > u32::MAX / 2 {
                break;
            }
            // An NPC holds a charge to its full, as its bursts do.
            let input = ActivationInput {
                release: full_charge_release(&self.component, cursor, next),
                ..ActivationInput::default()
            };
            let command = activation_command(next, run.actor, input, false, true);
            let recovering_ms = self.component.cooldown_remaining_ms;
            let advanced = advance_npc_swing(
                &mut self.component,
                carrier_reserve.as_deref_mut(),
                command,
                NpcSwingStart::default(),
            );
            if advanced.open_strike.is_some() {
                self.swing.open = advanced.open_strike;
            }
            if let Some(shot) = advanced.shot {
                started = Some(self.started(shot, next, recovering_ms, run));
            }
        }
        if self.cursor().is_none() {
            self.attack_name = None;
        }
        started
    }

    /// The blow that landed on `tick`. Its recovery runs from there, not from
    /// the run that caught up on it; one that starts none leaves the weapon the
    /// `recovering_ms` it had.
    fn started(
        &mut self,
        shot: ResolvedActivationShot,
        tick: u32,
        recovering_ms: f32,
        run: Run,
    ) -> StartedSwing {
        let since_ms = run.tick.wrapping_sub(tick) as f32 * run.tick_ms;
        let Press {
            pass,
            starts_cooldown,
            entry,
        } = self.swing.press;
        self.component.cooldown_remaining_ms = if starts_cooldown {
            (self.component.cooldown_remaining_ms - since_ms).max(0.0)
        } else {
            recovering_ms
        };
        let shot = freeze_weapon_shot(&self.component, shot);
        StartedSwing {
            attack_name: self.attack_name.clone().unwrap_or_default(),
            sounds: shot.sounds.clone(),
            action: Arc::clone(shot.action()),
            shot_id: shot.activation.shot_id,
            weapon: Arc::clone(&self.component.descriptor_identity),
            damage_type: shot.damage_type.as_deref().map(str::to_owned),
            cooldown: AttackCooldown {
                recovery_ms: shot.activation.recovery_ms - since_ms,
                starts: starts_cooldown,
                pass,
                spends_entry: pass.is_none(),
                entry,
            },
        }
    }
}

/// AI has no physical release channel. Its controller releases at authored full
/// charge; the shared executor retains all ordinary minimum, clamp, identity
/// and cancellation rules.
pub(super) fn full_charge_release(
    weapon: &WeaponComponent,
    cursor: ActivationCursor,
    tick: u32,
) -> Option<ActivationRelease> {
    if cursor.phase != ActivationPhase::Charging {
        return None;
    }
    let charge = action_program(weapon, cursor.mode, cursor.token.lane)?
        .timing
        .charge?;
    (tick.wrapping_sub(cursor.token.start_tick) >= charge.full_ticks).then_some(ActivationRelease {
        token: cursor.token,
        release_tick: tick,
    })
}
