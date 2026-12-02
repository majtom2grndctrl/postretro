// Observer weapon cues held until the render tick reaches the host tick of
// their event, so fire sounds, bursts and named events land with the drawn shot.
// See: context/lib/networking.md §Presentation events vs. replicated state
// (Observer cues present on the render tick)

use postretro_net::wire::{NetworkId, WeaponCue, WeaponCueAnchor, WeaponCueKind};

/// Unmatched cues one client holds at once. A cue waits at most one
/// interpolation delay plus the render clock's snap bound (≈ 45 ticks); this
/// covers ≈ 5.7 unmatched cues per tick sustained. At the bound the
/// earliest-tick cue presents early rather than any cue being dropped.
pub(crate) const MAX_HELD_UNMATCHED_CUES: usize = 256;

#[derive(Debug)]
struct HeldCue {
    cue: WeaponCue,
    /// Arrival order, the tie-break after the tick.
    arrival: u64,
}

impl HeldCue {
    fn key(&self) -> (u32, u64) {
        (self.cue.tick, self.arrival)
    }
}

/// Load figures for the measurement run.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldCueStats {
    /// Most cues held at once.
    pub(crate) peak: usize,
    /// Cues presented before their tick because the store was full.
    pub(crate) early_releases: u64,
}

/// Received cues awaiting their presentation frame, in (tick, arrival) order.
/// Bounded by [`MAX_HELD_UNMATCHED_CUES`]; cleared unfired by level unload and
/// demotion.
#[derive(Debug, Default)]
pub(crate) struct HeldCues {
    /// Sorted by [`HeldCue::key`].
    held: Vec<HeldCue>,
    next_arrival: u64,
    stats: HeldCueStats,
}

/// Whether `cue` names `pawn` as a contact target or among the damaged.
pub(crate) fn names_pawn(cue: &WeaponCue, pawn: NetworkId) -> bool {
    cue.damaged_pawns.contains(&pawn)
        || matches!(&cue.anchor, WeaponCueAnchor::Contacts(contacts)
            if contacts.iter().any(|contact| contact.target == Some(pawn)))
}

impl HeldCues {
    /// Hold an arriving cue. At the bound, the earliest-tick cue among the
    /// held and the arriving one presents now, into `presented`.
    pub(crate) fn receive(&mut self, cue: WeaponCue, presented: &mut Vec<WeaponCue>) {
        let arriving = HeldCue {
            cue,
            arrival: self.next_arrival,
        };
        self.next_arrival += 1;
        if self.held.len() >= MAX_HELD_UNMATCHED_CUES {
            self.stats.early_releases += 1;
            if self.held[0].key() > arriving.key() {
                presented.push(arriving.cue);
                return;
            }
            presented.push(self.held.remove(0).cue);
        }
        let mut at = self
            .held
            .partition_point(|held| held.key() <= arriving.key());
        // A shot's activate precedes its impact even when the host sent the
        // impact first: a client hitscan's HIT can be ingested on its FIRE's
        // admission tick, before that tick's activate cue publishes.
        if arriving.cue.kind == WeaponCueKind::Activate
            && let Some(impact) = self.held.iter().position(|held| {
                held.cue.kind == WeaponCueKind::Impact
                    && held.cue.shot_id == arriving.cue.shot_id
                    && held.cue.tick == arriving.cue.tick
            })
        {
            at = at.min(impact);
        }
        self.held.insert(at, arriving);
        self.stats.peak = self.stats.peak.max(self.held.len());
    }

    /// Present every cue due this frame into `presented`, in tick order then
    /// arrival order. A cue is due when the render tick has reached its tick,
    /// when no render tick is named yet, or when it names `local_pawn` (a hit
    /// on the local player presents as its damage reaches the client); every
    /// held cue of such a shot presents with it, before it.
    pub(crate) fn release_due(
        &mut self,
        render_server_tick: Option<f64>,
        local_pawn: Option<NetworkId>,
        presented: &mut Vec<WeaponCue>,
    ) {
        let Some(render_tick) = render_server_tick else {
            presented.extend(self.held.drain(..).map(|held| held.cue));
            return;
        };
        // Shots with a held cue naming the local pawn: every held cue of such
        // a shot is due now. Rare, so the common frame scans once and allocates
        // nothing.
        let local_hit = |held: &HeldCue| local_pawn.is_some_and(|pawn| names_pawn(&held.cue, pawn));
        let any_local_hit = self.held.iter().any(local_hit);
        let mut index = 0;
        while index < self.held.len() {
            let held = &self.held[index];
            let due = f64::from(held.cue.tick) <= render_tick
                || (any_local_hit
                    && self
                        .held
                        .iter()
                        .any(|other| other.cue.shot_id == held.cue.shot_id && local_hit(other)));
            if due {
                presented.push(self.held.remove(index).cue);
            } else {
                index += 1;
            }
        }
    }

    /// Put back a cue taken out of the store, keeping its original order.
    pub(crate) fn restore(&mut self, cue: WeaponCue, presented: &mut Vec<WeaponCue>) {
        self.receive(cue, presented);
    }

    /// Take the held impact cue naming `projectile`, if any: its projectile
    /// just mapped, so the cue now waits on that flight instead.
    pub(crate) fn take_projectile(&mut self, projectile: NetworkId) -> Option<WeaponCue> {
        let index = self
            .held
            .iter()
            .position(|held| held.cue.projectile == Some(projectile))?;
        Some(self.held.remove(index).cue)
    }

    /// Drop every held cue unfired: level unload and demotion.
    pub(crate) fn clear(&mut self) {
        self.held.clear();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn len(&self) -> usize {
        self.held.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn stats(&self) -> HeldCueStats {
        self.stats
    }
}

#[cfg(test)]
#[path = "held_cues_tests.rs"]
mod tests;
