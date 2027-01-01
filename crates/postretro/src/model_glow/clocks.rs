// When each glowing instance began, each animation state's glow, and each
// weapon's overheat latch, on the animation clock.
// See: context/lib/rendering_pipeline.md §9

use std::collections::HashMap;

use postretro_entities::EntityId;
use postretro_entities::components::brain::TravelVariant;
use postretro_entities::components::mesh::MeshAnimation;
use postretro_render_cpu::model_glow::GlowClock;

use super::GlowInstance;
use super::weapon_glows::NameId;
use crate::seam_carry::Heirs;

#[derive(Clone, Copy, Debug)]
struct Start {
    at: f64,
    /// Read this frame. One that was not has ended, and starts over if it
    /// returns.
    live: bool,
}

/// The run of one body's state glow.
#[derive(Clone, Debug)]
struct StateRun {
    /// The state current when last read, and when it was entered.
    state: String,
    entered_at: f64,
    start: Start,
}

/// Start times, each held while its subject is read every frame.
#[derive(Clone, Debug, Default)]
pub(super) struct GlowClocks {
    now: f64,
    instances: HashMap<GlowInstance, Start>,
    /// By holder and weapon name, so two weapons of one name share a start.
    latches: HashMap<(EntityId, NameId), Start>,
    states: HashMap<EntityId, StateRun>,
    /// The entity whose phase an heir draws by: the one a seam first took it from.
    phases: HashMap<EntityId, EntityId>,
}

impl GlowClocks {
    pub(super) fn begin_frame(&mut self, now: f64) {
        self.now = now;
    }

    /// The clock of an instance that began on the frame it was first read.
    pub(super) fn since_seen(&mut self, instance: GlowInstance) -> GlowClock {
        let phase = instance.phase(|id| self.phases.get(&id).copied().unwrap_or(id));
        started(self.now, self.instances.entry(instance), phase)
    }

    /// The starts and phases of what `heirs` stand in for go on as theirs, and
    /// the rest end. Which state a body was in stays behind with it.
    pub(super) fn pass_to(&mut self, heirs: &Heirs) {
        self.instances = std::mem::take(&mut self.instances)
            .into_iter()
            .filter_map(|(instance, start)| Some((instance.passed_to(heirs)?, start)))
            .collect();
        self.latches = heirs.keyed(std::mem::take(&mut self.latches));
        self.states.clear();
        self.phases = heirs
            .pairs()
            .map(|(left, heir)| (heir, self.phases.get(&left).copied().unwrap_or(left)))
            .collect();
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

    /// The clock of the glow `body`'s current animation state declares: from
    /// the state's entry, with no phase. It carries on where the mesh only
    /// steered into another variant of a looping state ([`steers`]).
    pub(super) fn since_entered(&mut self, body: EntityId, animation: &MeshAnimation) -> GlowClock {
        let state = &animation.current_state;
        let entered_at = animation.entered_at.unwrap_or(self.now);
        let run = self.states.entry(body).or_insert_with(|| StateRun {
            state: state.clone(),
            entered_at,
            start: Start {
                at: entered_at,
                live: true,
            },
        });
        if (run.state != *state || run.entered_at != entered_at)
            && !steers(animation, &run.state, state)
        {
            run.start.at = entered_at;
        }
        run.entered_at = entered_at;
        if run.state != *state {
            run.state.clone_from(state);
        }
        run.start.live = true;
        GlowClock {
            elapsed_seconds: self.now - run.start.at,
            phase: 0.0,
        }
    }

    /// Drop what was not read this frame.
    pub(super) fn end_frame(&mut self) {
        fn drop_ended<K>(starts: &mut HashMap<K, Start>) {
            starts.retain(|_, start| std::mem::take(&mut start.live));
        }
        drop_ended(&mut self.instances);
        drop_ended(&mut self.latches);
        self.states
            .retain(|_, run| std::mem::take(&mut run.start.live));
    }
}

/// Whether moving from state `from` to `to` changes only which way the mesh
/// travels: two looping variants of one base state, under one glow. To the
/// author they are one state. A one-shot's glow starts over with its clip.
fn steers(animation: &MeshAnimation, from: &str, to: &str) -> bool {
    fn base(state: &str) -> &str {
        TravelVariant::base_of(state).unwrap_or(state)
    }
    if from == to || base(from) != base(to) {
        return false;
    }
    let (Some(from), Some(to)) = (animation.states.get(from), animation.states.get(to)) else {
        return false;
    };
    from.looping && to.looping && from.glow == to.glow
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
