// Animation surface for skinned mesh entities: the `MeshAnimation` runtime
// state plus the module barrel re-exporting the state model, playback-rate
// machinery, transition verbs, and the resolve pass.
// See: context/lib/scripting.md §10.3 (Mesh Animation)

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

mod action_layer;
mod playback;
mod rate_scale;
mod resolve;
mod state;
mod transitions;

pub use action_layer::{ActionBlend, ActionClip, ActionFrom, ActionInterrupt, ActionLayer};
pub use playback::{PlaybackRateTarget, RATE_CHANGE_EPSILON, RATE_MAX, RATE_MIN};
pub use rate_scale::clamp_rate_scale;
pub use resolve::resolve_pending_animation_stamps;
pub use state::{
    AnimStamp, AnimationState, DEFAULT_CROSSFADE_MS, FadeSourceKind, InterruptPolicy,
    InterruptedOutgoing,
};
pub use transitions::{
    RestartResult, SwitchResult, restart_animation_clip, restart_animation_clip_and_fade,
    switch_animation_state,
};

/// The authored playback rate a state samples at before any locomotion scaling.
/// Also the serde-recovery default for the runtime-only rate fields.
pub(super) fn default_playback_rate() -> f32 {
    1.0
}

/// Default for [`MeshAnimation::speed_scale`]: locomotion rate-scaling is on
/// unless the archetype's `locomotion.speedScale` toggle explicitly disables it.
/// Absent `locomotion` block ⇒ `true`, preserving today's speed-scaled playback.
pub(super) fn default_speed_scale() -> bool {
    true
}

/// serde skip-if-absent predicate for [`MeshAnimation::speed_scale`]: the field
/// is omitted on serialize when it holds its default (`true`), so an archetype
/// that did not turn rate-scaling off round-trips without the key.
fn speed_scale_is_default(value: &bool) -> bool {
    *value == default_speed_scale()
}

/// Per-entity animation runtime state, present only on descriptor-spawned
/// entities that declared an `animations` block. `prop_mesh` entities leave
/// [`MeshComponent::animation`] as `None` and hold the model's authored rest
/// pose.
///
/// [`MeshComponent::animation`]: super::mesh::MeshComponent::animation
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshAnimation {
    /// Declared state map: state name → clip + loop + crossfade + interrupt.
    /// Copied in at spawn; never mutated at runtime except for `clip_index`
    /// resolution at level load.
    pub states: HashMap<String, AnimationState>,
    /// The state entered at spawn. Always names a declared state (parse-time
    /// validation of the descriptor's `animations` block). `"defaultState"` on
    /// the wire (boundary inventory).
    #[serde(rename = "defaultState")]
    pub default_state: String,
    /// The currently-active state name. Seeded to `default_state` at spawn —
    /// except on a brain-bearing entity, where spawn-time validation re-seats it
    /// to the behavior graph's rest animation (the `initial` state's) when the two
    /// disagree, so the enemy presents what its graph asks for rather than the
    /// mesh default it would otherwise hold until its first state change. See
    /// `components::brain::validate_brain_animation_states`.
    pub current_state: String,
    /// Clock timestamp the current state was entered at. `None` until the
    /// resolve pass fills it (pending).
    pub entered_at: AnimStamp,
    /// The state being faded *out of*, if a fade is active. Its outgoing clip
    /// keeps playing on its own timeline during the fade.
    pub previous_state: Option<String>,
    /// Clock timestamp the previous state was entered at — its own stamp, so the
    /// outgoing clip advances on its own timeline. `None` if no fade is active
    /// or the stamp is still pending.
    pub previous_entered_at: AnimStamp,
    /// Runtime-only playback rate for the current state. It is deliberately
    /// skipped by component serde: direct deserialization must restore the
    /// authored-rate default instead of the `f32` zero default.
    #[serde(skip, default = "default_playback_rate")]
    pub rate: f32,
    /// Multiplies [`Self::rate`] for as long as an NPC's `wield` activity draws
    /// its state, 1 otherwise. Its own field, so the stride clamp and the
    /// authored rate never see it. Every reader takes the product,
    /// [`Self::drawn_rate`]; [`Self::set_rate_scale`] is the one writer beside
    /// the reset on a state's entry. Runtime-only, like `rate`.
    #[serde(skip, default = "default_playback_rate")]
    pub rate_scale: f32,
    /// Animation-clock origin for the current state's rebased timeline. `None`
    /// with no entry stamp is pending; otherwise serde recovery uses `entered_at`.
    #[serde(skip, default)]
    pub rebase_time: AnimStamp,
    /// Accumulated current-state elapsed time at `rebase_time`.
    #[serde(skip, default)]
    pub rebase_elapsed: f64,
    /// Runtime-only [`Self::drawn_rate`] snapshot for the outgoing fade leg.
    #[serde(skip, default = "default_playback_rate")]
    pub previous_rate: f32,
    /// Rebased timeline origin for the outgoing fade leg.
    #[serde(skip, default)]
    pub previous_rebase_time: AnimStamp,
    /// Accumulated outgoing-leg elapsed time at `previous_rebase_time`.
    #[serde(skip, default)]
    pub previous_rebase_elapsed: f64,
    /// Whether locomotion rate-scaling applies to this entity's playback.
    /// Threaded from the archetype's `locomotion.speedScale` toggle at spawn
    /// (`data_archetype.rs`); `true` (default, absent block) keeps speed-scaled
    /// playback, `false` plays the authored cadence unscaled. `speedScale` on
    /// the wire; `#[serde(default)]` and skip-if-absent so the default
    /// round-trips without the key.
    #[serde(
        rename = "speedScale",
        default = "default_speed_scale",
        skip_serializing_if = "speed_scale_is_default"
    )]
    pub speed_scale: bool,
    /// What the active fade blends from (interrupted-state clip vs snapshot).
    /// Set by [`switch_animation_state`] per the entered state's interrupt policy.
    pub fade_source: FadeSourceKind,
    /// The outgoing source of the fade a `"smooth"` interrupt took over, stashed
    /// so the capture can reconstruct the in-flight blended pose at the interrupt
    /// instant. `Some` only between a smooth interrupt and the new fade's
    /// resolution; cleared on a non-interrupt switch, a hard cut/collapse, and
    /// when the fade completes. Runtime-only — `#[serde(skip)]` like
    /// `clip_index`, since it carries no durable meaning across a reload.
    #[serde(skip, default)]
    pub interrupted_outgoing: Option<InterruptedOutgoing>,
    /// Whether a player's presented lower body reads its travel as forward or
    /// backward motion. Hysteresis memory for the engine's locomotion selection,
    /// local to each peer: runtime-only and never replicated.
    #[serde(skip, default)]
    pub locomotion_direction: LocomotionDirection,
    /// Where a player's jump presentation stands: sequencing memory for the
    /// engine's jump states, local to each peer like `locomotion_direction`.
    #[serde(skip, default)]
    pub locomotion_jump: LocomotionJumpPhase,
    /// How many times [`switch_animation_state`] has moved this mesh to
    /// another state. An enemy's clip clock reads it to tell a switch off its
    /// drawn state from its own, even one switched off and back between two AI
    /// ticks. Serialized, so a restore reads the same switches as foreign as an
    /// unsaved run; excluded from equality. Never replicated: the wire carries
    /// only the state name.
    #[serde(default)]
    pub switches: SwitchCount,
    /// Looping states that start at clip time 0 rather than the entity's
    /// drawn phase: a repeating stance release's (`foundation`'s
    /// `repeating_release_states`), with their travel variants. Derived from
    /// the descriptor graph when the mesh is materialized, on host and client
    /// alike, so it is runtime-only and never replicated. Matched by state
    /// name and built only at mesh materialize: a behavior hot reload or a
    /// serde restore does not rebuild it, so a reload that adds or removes a
    /// release's `repeat` takes effect on the next spawn.
    #[serde(skip, default)]
    pub zero_phase_states: ZeroPhaseStates,
    /// Whether any declared state has a glow, so a frame need not search the
    /// states. Derived in [`Self::new`]; like the glows, never persisted.
    #[serde(skip, default)]
    pub declares_glow: bool,
    /// The action drawn over the base state this frame.
    #[serde(skip, default)]
    pub action: ActionLayer,
}

/// The looping states of one mesh that start at clip time 0 on entry. Derived
/// data, excluded from equality like [`SwitchCount`]: it is a pure function of
/// the descriptor the component was built from.
#[derive(Debug, Clone, Default)]
pub struct ZeroPhaseStates(Option<std::sync::Arc<[Box<str>]>>);

impl ZeroPhaseStates {
    /// The `bases` and every travel variant of each (`_left`, `_right`,
    /// `_backward`), which a release under target facing may draw.
    pub fn of<'a>(bases: impl IntoIterator<Item = &'a str>) -> Self {
        let states: Vec<Box<str>> = bases
            .into_iter()
            .flat_map(|base| {
                crate::components::brain::TravelVariant::ALL
                    .map(|variant| format!("{base}{}", variant.suffix()).into_boxed_str())
            })
            .collect();
        Self((!states.is_empty()).then(|| states.into()))
    }

    pub fn contains(&self, state: &str) -> bool {
        self.0
            .as_deref()
            .is_some_and(|states| states.iter().any(|known| &**known == state))
    }
}

impl PartialEq for ZeroPhaseStates {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// A switch counter that never takes part in component equality: it is
/// bookkeeping for one reader, and a component's identity does not change with
/// how many switches brought it to its current state.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SwitchCount(u32);

impl SwitchCount {
    pub fn get(self) -> u32 {
        self.0
    }

    pub(super) fn bump(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }
}

impl PartialEq for SwitchCount {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Which way a player's lower body faces relative to its travel. `Backward`
/// turns the legs to face against travel (toward aim) and selects backward
/// locomotion states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocomotionDirection {
    #[default]
    Forward,
    Backward,
}

/// A player's place in the engine's jump sequence. The `since` stamps are
/// animation-clock instants on the peer that wrote them, so a one-shot clip's
/// completion is judged from when this peer saw the motion begin. The airborne
/// phases keep the last airborne tick count they saw: a later count that is
/// lower began after a touchdown this peer never presented.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LocomotionJumpPhase {
    /// On the ground, or airborne too briefly to leave the ground stride.
    #[default]
    Grounded,
    /// Rising from a jump taken at `since`: `jump_up` plays.
    Rising { since: f64, air_ticks: u32 },
    /// Past the apex, or falling without a jump: `jump_loop` plays.
    Falling { air_ticks: u32 },
    /// Landed at walking pace at `since`: `jump_down` plays.
    Landing { since: f64 },
    /// Swimming: the swim selection plays, and a jump out of the water takes off
    /// however long the body has been off the ground.
    Afloat,
}

impl MeshAnimation {
    /// Build the runtime animation state for a freshly spawned descriptor
    /// entity: current = default, entry stamp pending, no active fade. Called by
    /// the data-archetype spawn path (`data_archetype.rs`) when materializing a
    /// descriptor entity with an `animations` block.
    pub fn new(states: HashMap<String, AnimationState>, default_state: String) -> Self {
        Self {
            declares_glow: states.values().any(|state| state.glow.is_some()),
            current_state: default_state.clone(),
            default_state,
            states,
            entered_at: None,
            previous_state: None,
            previous_entered_at: None,
            rate: default_playback_rate(),
            rate_scale: default_playback_rate(),
            rebase_time: None,
            rebase_elapsed: 0.0,
            previous_rate: default_playback_rate(),
            previous_rebase_time: None,
            previous_rebase_elapsed: 0.0,
            speed_scale: default_speed_scale(),
            fade_source: FadeSourceKind::Clip,
            interrupted_outgoing: None,
            locomotion_direction: LocomotionDirection::Forward,
            locomotion_jump: LocomotionJumpPhase::Grounded,
            switches: SwitchCount::default(),
            zero_phase_states: ZeroPhaseStates::default(),
            action: ActionLayer::default(),
        }
    }

    /// Override the locomotion `speed_scale` toggle, threading the archetype's
    /// `locomotion.speedScale` value through the spawn path at the
    /// [`MeshAnimation::new`] call site. Chainable so the descriptor spawn path
    /// keeps its single-expression construction.
    pub fn with_speed_scale(mut self, speed_scale: bool) -> Self {
        self.speed_scale = speed_scale;
        self
    }

    /// Set the looping states that start at clip time 0 ([`ZeroPhaseStates`]).
    pub fn with_zero_phase_states(mut self, states: ZeroPhaseStates) -> Self {
        self.zero_phase_states = states;
        self
    }

    /// The loop phase `state` starts at: the entity's drawn `phase`, or 0 for a
    /// repeating release's state. The renderer, hit zones and the enemy clip
    /// clock all read it, so the three agree.
    pub fn loop_phase(&self, state: &str, phase: f32) -> f32 {
        if self.zero_phase_states.contains(state) {
            0.0
        } else {
            phase
        }
    }
}

#[cfg(test)]
mod fade_tests;

#[cfg(test)]
pub(crate) mod test_support {
    //! Shared fixtures for the animation submodule test suites.
    use super::*;
    use crate::components::mesh::MeshComponent;
    use crate::registry::{EntityId, EntityRegistry, Transform};
    use glam::Vec3;

    pub(crate) fn usable_state(clip: &str, looping: bool, clip_index: usize) -> AnimationState {
        AnimationState {
            clip: clip.into(),
            looping,
            crossfade_ms: DEFAULT_CROSSFADE_MS,
            interrupt: InterruptPolicy::Smooth,
            travel_speed: None,
            max_playback_rate: None,
            scale_with_speed: true,
            playback_rate: None,
            clip_index: Some(clip_index),
            glow: None,
        }
    }

    pub(crate) fn two_state_animation() -> MeshAnimation {
        let mut states = HashMap::new();
        states.insert("idle".into(), usable_state("idle_clip", true, 0));
        states.insert("attack".into(), usable_state("attack_clip", false, 1));
        MeshAnimation::new(states, "idle".into())
    }

    pub(crate) fn spawn_animated(reg: &mut EntityRegistry) -> EntityId {
        let id = reg.spawn(Transform::default());
        reg.set_component(
            id,
            MeshComponent {
                model: "decraniated".into(),
                animation: Some(two_state_animation()),
                origin_offset: Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();
        id
    }
}
