// Effects a policy or a reaction names: the queue between them and the frame's
// particle pool, and what tells each throw from any other at its point.
// See: context/lib/entity_model.md §8

use std::sync::Arc;

use glam::Vec3;
use postretro_foundation::{MAX_PENDING_IMPACT_PARTICLE_REQUESTS, NamedThrowRequest};

use super::EntityRegistry;
use crate::reactions::emitter::{Emitter, EventMoment, ThrowSite};

/// Set in the order of a throw at an event's moment. Such throws count apart
/// from the tick's own, which had all been placed before any reaction ran.
const EVENT_THROW: u32 = 1 << 30;

#[derive(Debug, Clone, Default)]
pub(super) struct NamedThrows {
    pending: Vec<NamedThrowRequest>,
    /// How many throws each tick's events have made, for the ticks not yet
    /// drained.
    event_orders: Vec<(u64, u32)>,
}

impl NamedThrows {
    pub(super) fn clear_level(&mut self) {
        self.pending.clear();
        self.event_orders.clear();
    }

    fn next_event_order(&mut self, tick: u64) -> u32 {
        let known = self.event_orders.iter().position(|(at, _)| *at == tick);
        let index = known.unwrap_or_else(|| {
            self.event_orders.push((tick, 0));
            self.event_orders.len() - 1
        });
        let next = &mut self.event_orders[index].1;
        let order = *next;
        *next = order.wrapping_add(1);
        order | EVENT_THROW
    }
}

impl EntityRegistry {
    /// The moment of whatever the running tick raises now.
    pub fn event_moment(&self) -> EventMoment {
        EventMoment {
            tick: self.host_tick(),
            age_secs: self.hit_age_secs(),
        }
    }

    /// Queue a throw of the effect `effect` at `site`: one at each contact of an
    /// event that has them, else one. A point that is not finite throws nothing.
    pub fn throw_named_effect(&mut self, effect: &str, site: &ThrowSite) {
        let effect: Arc<str> = effect.into();
        match site {
            ThrowSite::Event {
                emitter: Emitter::Entity { origin, .. },
                moment,
            } => self.queue_named_throw(&effect, *origin, Vec3::ZERO, Vec3::ZERO, *moment),
            ThrowSite::Event {
                emitter: Emitter::Contacts(contacts),
                moment,
            } => {
                for contact in contacts {
                    self.queue_named_throw(
                        &effect,
                        contact.point,
                        contact.normal,
                        contact.direction,
                        *moment,
                    );
                }
            }
            ThrowSite::Point {
                point,
                normal,
                direction,
            } => self.queue_named_throw(&effect, *point, *normal, *direction, None),
        }
    }

    fn queue_named_throw(
        &mut self,
        effect: &Arc<str>,
        point: Vec3,
        normal: Vec3,
        direction: Vec3,
        moment: Option<EventMoment>,
    ) {
        if !point.is_finite() {
            return;
        }
        if self.named_throws.pending.len() >= MAX_PENDING_IMPACT_PARTICLE_REQUESTS {
            self.impacts.dropped = self.impacts.dropped.saturating_add(1);
            return;
        }
        let (tick, order, age_secs) = match moment {
            Some(EventMoment { tick, age_secs }) => {
                (tick, self.named_throws.next_event_order(tick), age_secs)
            }
            None => {
                let (tick, order) = self.next_throw_stamp();
                (tick, order, self.hit_age_secs())
            }
        };
        self.named_throws.pending.push(NamedThrowRequest {
            effect: Arc::clone(effect),
            point,
            normal,
            direction,
            tick,
            order,
            age_secs,
        });
    }

    /// Take the queued throws, in the order they were asked for.
    pub fn take_named_throws(&mut self) -> Vec<NamedThrowRequest> {
        // Only the running tick may still raise events: on a connected client,
        // whose tick never moves, the places count on.
        let running = self.host_tick();
        let throws = &mut self.named_throws;
        throws.event_orders.retain(|(tick, _)| *tick == running);
        std::mem::take(&mut throws.pending)
    }
}
