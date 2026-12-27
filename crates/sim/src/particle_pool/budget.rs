// How many particles may live, by blend, and who leaves for a new one.
// See: context/lib/entity_model.md §8.

use postretro_foundation::ParticleBlend;

use super::throw::MAX_UNFINISHED_LAYERS;

pub const MAX_LIVE_PARTICLES: usize = 65_536;
/// Cutout particles alive at once. Kept apart, so neither blend starves the
/// other.
pub const MAX_CUTOUT_PARTICLES: usize = 16_384;
pub const MAX_ADDITIVE_PARTICLES: usize = MAX_LIVE_PARTICLES - MAX_CUTOUT_PARTICLES;
/// Particles one emitter may keep alive.
pub const MAX_EMITTER_PARTICLES: usize = 4_096;

const WARNING_INTERVAL: f64 = 1.0;

/// What ran out.
#[derive(Clone, Copy)]
pub(super) enum Limit {
    Additive,
    Cutout,
    Emitter,
    ThrownLayers,
}

/// Live counts, and warnings held to one a second for each limit.
#[derive(Clone, Default)]
pub(super) struct Budget {
    additive: usize,
    cutout: usize,
    now: f64,
    warned: [Option<f64>; 4],
}

impl Budget {
    pub(super) fn set_time(&mut self, now: f64) {
        self.now = now;
    }

    pub(super) fn has_room(&self, blend: ParticleBlend) -> bool {
        match blend {
            ParticleBlend::Additive => self.additive < MAX_ADDITIVE_PARTICLES,
            ParticleBlend::Cutout => self.cutout < MAX_CUTOUT_PARTICLES,
        }
    }

    pub(super) fn enter(&mut self, blend: ParticleBlend) {
        *self.count(blend) += 1;
    }

    pub(super) fn leave(&mut self, blend: ParticleBlend) {
        *self.count(blend) -= 1;
    }

    fn count(&mut self, blend: ParticleBlend) -> &mut usize {
        match blend {
            ParticleBlend::Additive => &mut self.additive,
            ParticleBlend::Cutout => &mut self.cutout,
        }
    }

    pub(super) fn warn(&mut self, limit: Limit) {
        let now = self.now;
        let warned = &mut self.warned[limit as usize];
        if warned.is_some_and(|last| now - last < WARNING_INTERVAL) {
            return;
        }
        *warned = Some(now);
        match limit {
            Limit::Additive => log::warn!(
                "[Particles] live budget of {MAX_ADDITIVE_PARTICLES} additive particles reached; \
                 dropping the newest"
            ),
            Limit::Cutout => log::warn!(
                "[Particles] live budget of {MAX_CUTOUT_PARTICLES} cutout particles reached with \
                 none settled; dropping the newest"
            ),
            Limit::Emitter => log::warn!(
                "[Particles] an emitter reached its {MAX_EMITTER_PARTICLES} live particles; \
                 dropping its newest"
            ),
            Limit::ThrownLayers => log::warn!(
                "[Particles] {MAX_UNFINISHED_LAYERS} thrown layers are already waiting or \
                 running; dropping the newest"
            ),
        }
    }
}

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Link {
    settled: bool,
    previous: u32,
    next: u32,
}

/// Settled cutout particles from the one longest at rest to the newest: a list
/// threaded through a column of the pool, so a settle, a removal and the
/// oldest are each found at once.
#[derive(Clone)]
pub(super) struct SettledOrder {
    links: Vec<Link>,
    oldest: u32,
    newest: u32,
}

impl SettledOrder {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self {
            links: Vec::with_capacity(capacity),
            oldest: NONE,
            newest: NONE,
        }
    }

    pub(super) fn oldest(&self) -> Option<usize> {
        (self.oldest != NONE).then_some(self.oldest as usize)
    }

    /// Add the pool's next particle, not settled.
    pub(super) fn push(&mut self) {
        self.links.push(Link {
            settled: false,
            previous: NONE,
            next: NONE,
        });
    }

    pub(super) fn settle(&mut self, index: usize) {
        self.links[index] = Link {
            settled: true,
            previous: self.newest,
            next: NONE,
        };
        *self.next_of(self.newest) = index as u32;
        self.newest = index as u32;
    }

    /// Follow the pool's own swap-removal.
    pub(super) fn swap_remove(&mut self, index: usize) {
        let gone = self.links[index];
        if gone.settled {
            *self.next_of(gone.previous) = gone.next;
            *self.previous_of(gone.next) = gone.previous;
        }
        self.links.swap_remove(index);
        // The last particle now sits at `index`; its neighbours follow it.
        if let Some(&moved) = self.links.get(index)
            && moved.settled
        {
            *self.next_of(moved.previous) = index as u32;
            *self.previous_of(moved.next) = index as u32;
        }
    }

    pub(super) fn clear(&mut self) {
        self.links.clear();
        self.oldest = NONE;
        self.newest = NONE;
    }

    /// What follows `index`; the head of the list where there is none before.
    fn next_of(&mut self, index: u32) -> &mut u32 {
        match index {
            NONE => &mut self.oldest,
            index => &mut self.links[index as usize].next,
        }
    }

    fn previous_of(&mut self, index: u32) -> &mut u32 {
        match index {
            NONE => &mut self.newest,
            index => &mut self.links[index as usize].previous,
        }
    }
}
