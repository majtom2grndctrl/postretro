// Impact burst intake: the queue between hit producers and the frame's
// particle pool, and what a producer reads to fill a request.
// See: context/lib/entity_model.md §5

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_foundation::{ImpactParticleRequest, MAX_PENDING_IMPACT_PARTICLE_REQUESTS};

use super::{EntityId, EntityRegistry, names::NameTable};
use crate::provenance::DescriptorProvenance;

/// Local impact intake; never visited by presentation transport routing.
#[derive(Debug, Clone, Default)]
pub(super) struct ImpactIntake {
    pub(super) requests: Vec<ImpactParticleRequest>,
    pub(super) dropped: usize,
    pub(super) last_warning: Option<Instant>,
    /// The fixed tick `next_order` counts within.
    order_tick: u64,
    next_order: u32,
    hit_age_secs: f32,
    names: NameTable,
    /// What each display copy of a host's body is: it carries no provenance.
    replicated_bodies: HashMap<EntityId, Arc<str>>,
}

impl ImpactIntake {
    /// Drop every queued burst. Interned names stay: they are the mod's, not
    /// the level's.
    pub(super) fn clear_level(&mut self) {
        self.requests.clear();
        self.dropped = 0;
        self.last_warning = None;
        self.next_order = 0;
        self.replicated_bodies.clear();
    }

    pub(super) fn forget_body(&mut self, id: EntityId) {
        self.replicated_bodies.remove(&id);
    }
}

impl EntityRegistry {
    /// Queue one local cosmetic impact burst, preserving raise order across
    /// ticks. The queue grows to a stalled frame's hits and keeps its storage;
    /// past the safety bound the newest drops.
    pub fn push_impact_particle_request(&mut self, request: ImpactParticleRequest) {
        if self.impacts.requests.len() < MAX_PENDING_IMPACT_PARTICLE_REQUESTS {
            self.impacts.requests.push(request);
        } else {
            self.impacts.dropped = self.impacts.dropped.saturating_add(1);
        }
    }

    /// Move local impact requests into retained frame scratch, emptying `out`
    /// first. Overflow diagnostics run here, once per frame, rather than on the
    /// fixed-tick producer path.
    pub fn drain_impact_particle_requests_into(&mut self, out: &mut Vec<ImpactParticleRequest>) {
        self.drain_impact_particle_requests_at(out, Instant::now());
    }

    pub(super) fn drain_impact_particle_requests_at(
        &mut self,
        out: &mut Vec<ImpactParticleRequest>,
        now: Instant,
    ) {
        let intake = &mut self.impacts;
        out.clear();
        out.append(&mut intake.requests);
        if intake.dropped != 0
            && intake
                .last_warning
                .is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_secs(1))
        {
            log::warn!(
                "[Particles] impact particle request queue full; dropped {} bursts",
                intake.dropped
            );
            intake.last_warning = Some(now);
            intake.dropped = 0;
        }
    }

    /// The fixed tick and this throw's place within it. Every throw takes one,
    /// a hit's and a policy's alike, so two at one point on one tick differ. A
    /// connected client runs no host tick, so its places count on.
    pub fn next_throw_stamp(&mut self) -> (u64, u32) {
        let tick = self.host_tick();
        let intake = &mut self.impacts;
        if intake.order_tick != tick {
            intake.order_tick = tick;
            intake.next_order = 0;
        }
        let order = intake.next_order;
        intake.next_order = order.wrapping_add(1);
        (tick, order)
    }

    /// The age, in seconds, a hit found now has at the start of the frame step
    /// that draws it: negative inside that frame. See
    /// [`Self::set_hit_age_secs`].
    pub fn hit_age_secs(&self) -> f32 {
        self.impacts.hit_age_secs
    }

    /// State what [`Self::hit_age_secs`] answers. The frame loop sets it at each
    /// fixed tick, and again once its ticks are done.
    pub fn set_hit_age_secs(&mut self, age_secs: f32) {
        self.impacts.hit_age_secs = age_secs;
    }

    /// `name`, shared: a name met before allocates nothing.
    pub fn intern_name(&mut self, name: &str) -> Arc<str> {
        self.impacts.names.intern(name)
    }

    /// Name the descriptor the host's body behind the display copy `id` came
    /// from, until that copy despawns.
    pub fn set_replicated_body_name(&mut self, id: EntityId, name: &str) {
        if self.exists(id) {
            let name = self.impacts.names.intern(name);
            self.impacts.replicated_bodies.insert(id, name);
        }
    }

    /// The canonical name of the descriptor a live entity came from, shared; a
    /// display copy's is its host body's. `None` for one from no descriptor, or
    /// gone.
    pub fn body_name(&mut self, id: EntityId) -> Option<Arc<str>> {
        let Ok(provenance) = self.get_component::<DescriptorProvenance>(id) else {
            return self.impacts.replicated_bodies.get(&id).cloned();
        };
        let name = &provenance.canonical_name;
        if let Some(known) = self.impacts.names.known(name) {
            return Some(known);
        }
        let name = name.clone();
        Some(self.impacts.names.intern(&name))
    }

    /// [`Self::body_name`] without sharing it.
    pub fn descriptor_name(&self, id: EntityId) -> Option<&str> {
        match self.get_component::<DescriptorProvenance>(id) {
            Ok(provenance) => Some(&provenance.canonical_name),
            Err(_) => self.impacts.replicated_bodies.get(&id).map(AsRef::as_ref),
        }
    }

    /// The name of the damage type a hit typed `index` deals: that type, else
    /// the mod's default. `None` without either.
    pub fn dealt_damage_type_name(&mut self, index: Option<u16>) -> Option<Arc<str>> {
        let vocabulary = Arc::clone(self.defense_vocabulary());
        let dealt = vocabulary.dealt_type_index(index)?;
        let declared = vocabulary.damage_types.get(usize::from(dealt))?;
        Some(self.impacts.names.intern(&declared.name))
    }
}
