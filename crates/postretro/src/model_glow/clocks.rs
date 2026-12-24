// When each glowing instance began, and when each weapon's overheat latch set,
// on the animation clock.
// See: context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use postretro_entities::EntityId;
use postretro_render_cpu::model_glow::GlowClock;

use super::GlowInstance;
use super::weapon_glows::NameId;

#[derive(Clone, Copy, Debug)]
struct Start {
    at: f64,
    /// Read this frame. One that was not has ended, and starts over if it
    /// returns.
    live: bool,
}

/// Start times, each held while its subject is read every frame.
#[derive(Debug, Default)]
pub(super) struct GlowClocks {
    now: f64,
    instances: HashMap<GlowInstance, Start>,
    /// By holder and weapon name, so two weapons of one name share a start.
    latches: HashMap<(EntityId, NameId), Start>,
}

impl GlowClocks {
    pub(super) fn begin_frame(&mut self, now: f64) {
        self.now = now;
    }

    /// The clock of an instance that began on the frame it was first read.
    pub(super) fn since_seen(&mut self, instance: GlowInstance, phase: f32) -> GlowClock {
        started(self.now, self.instances.entry(instance), phase)
    }

    /// The clock of a holder's overheated weapon, from the frame its latch set
    /// and with no phase, so the glow starts at its beginning. `None` while the
    /// latch is clear, which ends the run.
    pub(super) fn since_latched(
        &mut self,
        weapon: (EntityId, NameId),
        latched: bool,
    ) -> Option<GlowClock> {
        if !latched {
            self.latches.remove(&weapon);
            return None;
        }
        Some(started(self.now, self.latches.entry(weapon), 0.0))
    }

    /// Drop what was not read this frame.
    pub(super) fn end_frame(&mut self) {
        fn drop_ended<K>(starts: &mut HashMap<K, Start>) {
            starts.retain(|_, start| std::mem::take(&mut start.live));
        }
        drop_ended(&mut self.instances);
        drop_ended(&mut self.latches);
    }
}

fn started<K: std::hash::Hash + Eq>(
    now: f64,
    entry: std::collections::hash_map::Entry<'_, K, Start>,
    phase: f32,
) -> GlowClock {
    let start = entry.or_insert(Start {
        at: now,
        live: true,
    });
    start.live = true;
    GlowClock {
        elapsed_seconds: now - start.at,
        phase,
    }
}
