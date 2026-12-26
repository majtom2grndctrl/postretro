// Player movement component: live state carried on the player entity.
// Owns `MovementState` (per-tick intent dispatcher) and `refresh_on_landing`
// (unified ability-budget landing-refresh point). Materialized at spawn from
// `PlayerMovementDescriptor`; mutated each tick by the physics-owned movement tick.
//
// See: context/lib/entity_model.md §7 (collision/movement)
//      context/lib/movement.md §4 (state-machine seam)
//      context/lib/movement.md §6 (input forgiveness)

use glam::Vec3;
use serde::{Deserialize, Serialize};

// Cross-module (game-logic stage) import: the bound dash expressions the
// component holds are `BoundProgram<MovementScope>` from the `movement` module.
// This mirrors the reverse import (`movement/scope.rs` references
// `PlayerMovementComponent`); both modules are game-logic-stage, so no subsystem
// boundary is crossed.
use crate::KnockbackResponse;
use crate::data_descriptors::{
    AirParams, BoolOrIr, CapsuleParams, CrouchParams, DashParams, FallParams, ForgivenessParams,
    GroundParams, NumberOrIr, PlayerMovementDescriptor, SlideParams, SlopeParams, SwimParams,
    VaultParams, ViewFeelParams,
};
use crate::ir::{BakedIr, BindError, BoundProgram, CURRENT_IR_VERSION, IrNode, bind};
use crate::movement::MovementScope;

/// Capsule half-heights within this many metres are the same size. Resizes
/// write the standing reference exactly; the band only absorbs float noise.
const CAPSULE_SIZE_EPSILON: f32 = 1.0e-4;

/// Live player ground reference. `Mover` stores the compile-time PRL mover id,
/// not a network id, so the foundation component stays net-agnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GroundRef {
    #[default]
    Airborne,
    World,
    Mover(u32),
}

impl GroundRef {
    pub fn is_grounded(self) -> bool {
        !matches!(self, Self::Airborne)
    }
}

/// Bound dash value expressions, one slot per expression-capable
/// [`DashParams`] field. A slot is `Some` exactly when the corresponding field
/// is authored as an expression ([`NumberOrIr::Ir`] / [`BoolOrIr::Ir`]); a
/// literal field leaves it `None` and reads its bare value directly.
///
/// This is DERIVED data: [`PlayerMovementComponent::from_descriptor`] is the sole
/// builder, binding each expression against [`MovementScope::for_validation`].
/// The same static type table already validated the expressions at descriptor
/// declaration (see `validate_dash_expr` in `data_descriptors.rs`), so a bind
/// failure here is unreachable in practice; if it ever occurs `from_descriptor`
/// warns once and materializes with dash disabled.
///
/// Not serialized (`#[serde(skip)]` on the component field) and compared as
/// always-equal: it carries no authoritative state, only programs re-derivable
/// from `dash`, which IS serialized and compared.
#[derive(Debug, Default, Clone)]
pub struct DashPrograms {
    pub boost_speed: Option<BoundProgram<MovementScope>>,
    pub momentum_retention: Option<BoundProgram<MovementScope>>,
    pub steer_control: Option<BoundProgram<MovementScope>>,
    pub dash_drag: Option<BoundProgram<MovementScope>>,
    pub cooldown_ms: Option<BoundProgram<MovementScope>>,
    pub preserve_vertical: Option<BoundProgram<MovementScope>>,
}

impl PartialEq for DashPrograms {
    /// Programs are derived from `dash` (which is compared), so two components
    /// with equal `dash` fields have equivalent programs by construction. Treat
    /// them as always equal so `PlayerMovementComponent`'s derived `PartialEq`
    /// rests entirely on the authoritative descriptor fields.
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl DashPrograms {
    /// Bind every expression-form field of `dash` against the validation scope,
    /// producing the per-field bound-program slots. Returns `Err` on the first
    /// bind failure (unreachable post-declaration; `from_descriptor` degrades to
    /// dash-disabled if it ever fires). A literal field yields a `None` slot.
    fn from_dash(dash: &DashParams) -> Result<Self, BindError> {
        Ok(Self {
            boost_speed: bind_number_field(&dash.boost_speed)?,
            momentum_retention: bind_number_field(&dash.momentum_retention)?,
            steer_control: bind_number_field(&dash.steer_control)?,
            dash_drag: bind_number_field(&dash.dash_drag)?,
            cooldown_ms: bind_number_field(&dash.cooldown_ms)?,
            preserve_vertical: bind_bool_field(&dash.preserve_vertical)?,
        })
    }
}

/// Bind a number dash field's expression against the validation scope, or `None`
/// when the field is a literal. The IR node is wrapped in a read-only [`BakedIr`]
/// envelope, mirroring the declaration-time validation in `data_descriptors.rs`.
fn bind_number_field(field: &NumberOrIr) -> Result<Option<BoundProgram<MovementScope>>, BindError> {
    match field {
        NumberOrIr::Literal(_) => Ok(None),
        NumberOrIr::Ir(node) => bind_dash_node(node).map(Some),
    }
}

/// Boolean analogue of [`bind_number_field`].
fn bind_bool_field(field: &BoolOrIr) -> Result<Option<BoundProgram<MovementScope>>, BindError> {
    match field {
        BoolOrIr::Literal(_) => Ok(None),
        BoolOrIr::Ir(node) => bind_dash_node(node).map(Some),
    }
}

/// Wrap an [`IrNode`] in a read-only [`BakedIr`] envelope and bind it against
/// [`MovementScope::for_validation`] — the same scope and envelope the
/// declaration-time validator used, so the bind cannot newly fail here.
fn bind_dash_node(node: &IrNode) -> Result<BoundProgram<MovementScope>, BindError> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: node.clone(),
    };
    bind(&baked, &MovementScope::for_validation())
}

/// Payload-free identifier for the closed movement-state vocabulary. Render-rate
/// presentation and reaction dispatch use this instead of carrying a state's
/// timers, boost, or eye interpolation payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementStateKind {
    Normal,
    Dash,
    Crouch,
    Slide,
    Swim,
    Vault,
}

/// The player's active movement state. Mutually-exclusive: exactly one state
/// owns the per-tick velocity intent at a time. `tick` dispatches to the
/// active state's intent step, runs the shared collision substrate, then
/// applies any transition the intent returns. Six states exist today:
/// `Normal` (walk/run/jump/air-control baseline), `Dash` (directional
/// velocity-impulse burst), `Crouching` (reduced-speed locomotion with a
/// shrunk collision capsule), `Sliding` (speed-preserving crouched motion),
/// `Swim` (3D fluid locomotion, entered by immersion rather than input) and
/// `Vault` (a timed mantle onto a ledge). Wall-run plugs in behind the same seam.
///
/// See: context/lib/movement.md §4 (state-machine seam).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum MovementState {
    /// Baseline locomotion: gravity, jump/air-jump, ground acceleration,
    /// ground friction, airborne cap. The behavior-unchanged baseline.
    #[default]
    Normal,
    /// Active dash burst. Carries the per-dash state that lives only while the
    /// dash is active: an elapsed-time guard against `DASH_MAX_MS` and the live
    /// additive boost vector (the D4 layer that `dash_drag` decays). The
    /// cooldown timer and air-dash charge counter persist across states, so
    /// they live on the component, not here.
    ///
    /// `elapsed_ms` accumulates `dt * 1000` each tick; the dash exits when it
    /// reaches `DASH_MAX_MS`. `boost` is the horizontal additive vector layered
    /// on top of the retained base velocity — only this layer decays under
    /// `dash_drag`.
    Dash { elapsed_ms: f32, boost: Vec3 },
    /// Active crouch. The player runs `Normal`-style gravity/locomotion but
    /// targets the crouch speed tier and holds a shrunk collision capsule.
    /// `eye_current` is the live smoothing source for the eye-height
    /// interpolation (D3): each tick it advances exponentially toward the
    /// crouched eye target and is written into `component.capsule.eye_height`
    /// for the camera follow to read. It lives on the state (not the component)
    /// because it is meaningful only while crouched — exactly like `Dash`'s
    /// `elapsed_ms`/`boost`. The standing reference dimensions the stand-up
    /// resize/probe need persist on the component (`standing_half_height` /
    /// `standing_eye_height`), since the live `capsule` is the crouched size.
    Crouching { eye_current: f32 },
    /// Active speed-preserving slide. `boost` is the horizontal momentum banked
    /// at entry (and subsequently slope-accelerated, steered, and drag-decayed),
    /// while `elapsed_ms` guards the committed minimum and hard maximum duration.
    /// `eye_current` is the crouch-eye smoothing source, carried explicitly so a
    /// slide handoff into `Crouching` remains visually continuous.
    Sliding {
        elapsed_ms: f32,
        boost: Vec3,
        eye_current: f32,
    },
    /// Swimming in a fluid volume. Entered from any state when the tick's
    /// resolved immersion reaches the descriptor's `swim.enter_depth`, left when
    /// it falls below `swim.exit_depth` or on a fluid jump. The fluid jump fires
    /// only from a pawn already in `Swim` at tick start, never on the tick it
    /// enters. `fluid` is the fluid
    /// index (into the active fluid table: the host's on a connected client) the
    /// swimmer is in, set on entry and followed while it swims, so the exit edge
    /// still names the fluid left after the pawn is already dry. Presentation
    /// reads it; movement never does (drag comes from each tick's resolve). The
    /// capsule is standing size unless forced posture holds it crouched or a
    /// blocked growth has not yet restored it. The re-entry latch outlives the
    /// state, so it lives on the component.
    Swim { fluid: u16 },
    /// Mantling onto a ledge along a timed path whose move over the top
    /// overlaps the end of the rise (physics `VaultPath`). Entered at
    /// the pre-intent stage when the ledge probe finds a reachable top.
    /// `target` is the landing feet position and `start_offset` the entry feet
    /// position minus `target`, both mover-local when `mover` is set and world
    /// otherwise, so a ledge on a moving mover is landed on where it now is.
    /// `entry_speed` is the horizontal speed at entry, restored along the exit
    /// direction (`-start_offset` horizontal). `elapsed_ms` is the vault
    /// clock, whole ticks of `dt * 1000` written fresh each tick (physics
    /// `vault_clock`), counting toward the descriptor's `vault.duration_ms`.
    Vault {
        elapsed_ms: f32,
        target: Vec3,
        start_offset: Vec3,
        mover: Option<u32>,
        entry_speed: f32,
    },
}

impl MovementState {
    /// The payload-free member of the closed movement-state vocabulary.
    pub const fn kind(&self) -> MovementStateKind {
        match self {
            Self::Normal => MovementStateKind::Normal,
            Self::Dash { .. } => MovementStateKind::Dash,
            Self::Crouching { .. } => MovementStateKind::Crouch,
            Self::Sliding { .. } => MovementStateKind::Slide,
            Self::Swim { .. } => MovementStateKind::Swim,
            Self::Vault { .. } => MovementStateKind::Vault,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerMovementComponent {
    pub capsule: CapsuleParams,
    pub ground_params: GroundParams,
    pub air: AirParams,
    pub fall: FallParams,
    /// How steep this pawn climbs, and what happens past that.
    #[serde(default)]
    pub slopes: SlopeParams,
    /// How far the model reaches from its centre, metres, for body spacing
    /// alone. `None` is the capsule's radius.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing_radius: Option<f32>,
    /// [`SlopeParams::cos_footing`] of `slopes`, precomputed at materialization
    /// so the per-tick floor check is a single dot-product compare. A surface
    /// counts as walkable when the contact normal's Y component (the dot with
    /// world-up) is at least this value.
    pub cos_walkable: f32,
    /// Optional dash tuning, materialized from the descriptor's `dash` field.
    /// `None` ⇒ dash disabled: the `Normal` → `Dash` transition never fires and
    /// no dash impulse is ever applied.
    pub dash: Option<DashParams>,
    /// Bound dash value expressions, one slot per expression-capable `dash`
    /// field (`None` for literal fields). DERIVED from `dash` by
    /// `from_descriptor` — never authored, never serialized (`#[serde(skip)]`),
    /// and compared always-equal (see [`DashPrograms`]). When `dash` is `None`
    /// every slot is `None`. The dash intent paths read these to evaluate the
    /// expression form; literal fields skip eval entirely.
    #[serde(skip)]
    pub dash_programs: DashPrograms,
    /// Optional crouch tuning, materialized from the descriptor's `crouch`
    /// field. `None` ⇒ crouch disabled.
    pub crouch: Option<CrouchParams>,
    /// Optional slide tuning, materialized from the descriptor's `slide`
    /// field. `None` ⇒ slide disabled. Slide depends on crouched capsule
    /// dimensions, so a descriptor that enables slide without crouch visibly
    /// degrades to this disabled state during materialization.
    pub slide: Option<SlideParams>,
    /// Optional swim tuning, materialized from the descriptor's `swim` field.
    /// `None` ⇒ the pawn cannot swim and walks fluid floors.
    pub swim: Option<SwimParams>,
    /// Optional vault tuning, materialized from the descriptor's `vault` field.
    /// `None` ⇒ the pawn never vaults and the ledge probe never casts.
    #[serde(default)]
    pub vault: Option<VaultParams>,
    /// Optional first-person view-feel tuning (head bob, strafe tilt, ambient
    /// sway), materialized from the descriptor's `view_feel` field. `None` ⇒
    /// view feel disabled. A render-only camera effect consumed by the
    /// render-rate evaluator in `view_feel.rs`, called from `main.rs`; movement logic never reads it.
    pub view_feel: Option<ViewFeelParams>,
    /// Optional landing and jumping sound keys, materialized from the
    /// descriptor's `sounds`. Presentation only; movement logic never reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sounds: Option<crate::data_descriptors::MovementSounds>,
    /// Configured STANDING capsule half-height — the reference value the
    /// stand-up resize/probe grow back to. Seeded from `desc.capsule.half_height`
    /// at materialization and never mutated. Distinct from the live
    /// `capsule.half_height`, which the crouch intent shrinks to the crouched
    /// size; the standing target must come from this fixed reference, never read
    /// back from the possibly-crouched live capsule.
    pub standing_half_height: f32,
    /// Configured STANDING eye-height — the reference the eye interpolates back
    /// to when standing. Seeded from `desc.capsule.eye_height`, never mutated.
    pub standing_eye_height: f32,
    pub ground: GroundRef,
    /// Total collision-resolved velocity, including the protected knockback and
    /// push-drift layers.
    pub velocity: Vec3,
    #[serde(default)]
    pub knockback_velocity: Vec3,
    /// Protected drift a push volume's push has built up, already included in
    /// `velocity`. While swimming it carries the full 3D push; outside `Swim`
    /// it is horizontal (`y` is 0), since vertical push joins locomotion
    /// directly there, and leaving swim folds its `y` into locomotion. Intent
    /// speed caps and steering never see it; collision projects it like
    /// knockback, and the medium decays it: the fluid's viscosity while
    /// swimming, ground friction while grounded, nothing airborne.
    #[serde(default)]
    pub push_velocity: Vec3,
    #[serde(default)]
    pub knockback: KnockbackResponse,
    /// The most recent walkable floor-contact normal, forwarded by the
    /// collision substrate after each tick. Per-state intents read this on
    /// their following tick instead of querying collision directly.
    pub last_floor_normal: Option<Vec3>,
    pub air_jumps_remaining: u32,
    /// Air-dash charges left before landing. Seeded from `dash.air_dashes` at
    /// construction (0 when dash is disabled) and refreshed on landing through
    /// `refresh_on_landing`. Distinct from the descriptor's `air_dashes` max —
    /// this is the live count consumed by airborne dashes.
    pub air_dashes_remaining: u32,
    /// Dash cooldown timer in milliseconds. Armed to `dash.cooldown_ms` on dash
    /// entry and decremented unconditionally each tick in `tick` (outside the
    /// per-state intent dispatch) so it advances in every state. A dash may
    /// only fire when this has reached 0.
    pub dash_cooldown_ms: f32,
    /// Consecutive ticks the player has spent without floor contact. Used to
    /// gate `landed` event emission so the 1-tick airborne blip introduced by
    /// the step-up probe's vertical lift cannot fire spurious landings during
    /// normal walking. Reset to 0 on any tick with floor contact; incremented
    /// otherwise.
    pub air_ticks: u32,
    /// Stuck-stop deadzone: when enabled, the slide loop zeroes horizontal
    /// velocity and rolls back XZ position when contradictory wall normals
    /// (≥60° apart horizontally) are seen within the same tick AND net
    /// horizontal displacement is below `stuck_stop_threshold`. This is the
    /// geometric signature of a corner wedge; max-iteration exhaustion alone
    /// does not trigger it. Suppresses orbital jitter in interior corners.
    /// Disable for gameplay scenarios that want looser physics-driven
    /// micro-motion.
    pub stuck_stop_enabled: bool,
    /// Horizontal-displacement threshold (metres). The deadzone fires only
    /// when contradictory wall normals were seen and net XZ displacement
    /// this tick is below this value. Tuned well below a single tick's
    /// normal displacement at the canonical ground speed (7 m/s × 1/60 s ≈
    /// 0.117 m) yet above floating-point and skin-distance noise (~1e-4 m).
    pub stuck_stop_threshold: f32,
    /// The active movement state. Drives `tick`'s per-tick velocity-intent
    /// dispatch. Defaults to `Normal`. NOT preserved across descriptor hot-reload:
    /// `from_descriptor` reseeds `dash_cooldown_ms` to 0 and refills
    /// `air_dashes_remaining` from the new descriptor, so an in-flight `Dash`
    /// surviving a swap would continue with a cleared cooldown and a full charge
    /// budget — a gameplay-state/budget mismatch. Resetting to `Normal` prevents it.
    pub movement_state: MovementState,
    // --- Input-forgiveness state (coyote time + jump buffer) ---
    //
    // Plain component fields (NOT per-state live data): `Normal` reads them
    // globally and the edges are derived ONCE per tick before the intents run.
    // The windows are materialized from the descriptor; the timers advance off
    // the same `dt` the dash cooldown uses (`dt * 1000` ms per tick). See
    // context/lib/movement.md §6 (input-forgiveness decision).
    /// Coyote-time window in milliseconds (materialized from the descriptor).
    /// `0` disables coyote time. A grounded jump is permitted while
    /// `coyote_timer_ms <= coyote_ms` after ground is lost.
    pub coyote_ms: f32,
    /// Jump-buffer window in milliseconds (materialized from the descriptor).
    /// `0` disables jump buffering.
    pub jump_buffer_ms: f32,
    /// Milliseconds since ground was last held, accumulated while airborne and
    /// reset to 0 at the landing-refresh point. The coyote ground-jump edge is
    /// armed while this is within `coyote_ms` (and no jump has been spent).
    pub coyote_timer_ms: f32,
    /// Milliseconds a pending buffered jump has left to live, counted DOWN each
    /// airborne tick. `0` means no buffer is pending. Set to `jump_buffer_ms`
    /// when jump is pressed airborne; cleared on consumption (the landing tick)
    /// or when it expires before landing (the buffer drops with no jump).
    pub jump_buffer_timer_ms: f32,
    /// Set when ANY jump (grounded, coyote-grounded, or air) fires; cleared at
    /// the landing-refresh point. Gates coyote so it cannot re-arm once a jump
    /// has been spent for the current airborne stretch.
    pub jump_spent: bool,
    /// Set by a fluid jump: swim cannot re-enter until the tick's immersion
    /// first falls below `swim.exit_depth`, which clears it. Predicted state,
    /// replicated and restored by the reconcile merge like `jump_spent`.
    #[serde(default)]
    pub swim_reentry_latched: bool,
    /// While set, no vault starts. Declared pawns derive it from movement
    /// abilities at every profile adoption/restamp, including before replay;
    /// a refused profile also breaks an active vault at that write. Undeclared
    /// pawns receive the sim's HP-derived bar before forward ticks, and replay
    /// retains that value. Component rebuilds carry it. Neither replicated nor
    /// serialized.
    #[serde(skip)]
    pub vault_barred: bool,
    /// Relocation identity and arrival latches survive prediction and replay.
    #[serde(default)]
    pub teleport: crate::movement::TeleportState,
    #[serde(default = "super::life_state::undeclared_life_state")]
    pub life_state: u8,
    #[serde(default)]
    pub life_state_elapsed_ticks: u32,
    /// Counts this pawn's entries into a life state, respawn included,
    /// wrapping. Unlike elapsed, which a leave and re-entry within one tick
    /// can return to the value it held, any entry changes it, so the host's
    /// assist reset and completion re-check compare it to detect a re-entry.
    /// Host-local: component rebuilds carry it; never replicated or
    /// serialized.
    #[serde(skip)]
    pub life_state_entry: u32,
    /// Counts this pawn's respawns, wrapping: the respawn drain bumps it, a
    /// script respawn included; a down, revive, second wind or `setLifeState`
    /// never does. NPCs stamp it on what they keep about the pawn (target,
    /// turns, wait clock, meter, attacker ledger) and shots stamp their
    /// firer's, so a respawn reads as a stored difference. Host-local:
    /// component rebuilds carry it; never replicated or serialized.
    #[serde(skip)]
    pub life_counter: u32,
    #[serde(default)]
    pub life_state_table_revision: u8,
    // Derived from the matching profile at state adoption, never from local
    // descriptors during client replay. Consumers use player_capability.
    #[serde(skip)]
    pub life_movement_abilities: bool,
    #[serde(skip)]
    pub life_look: bool,
    #[serde(skip)]
    pub life_fire: bool,
    #[serde(skip)]
    pub life_switch_weapon: bool,
    #[serde(skip)]
    pub life_reload: bool,
    #[serde(skip)]
    pub life_use: bool,
    #[serde(skip)]
    pub life_touch: bool,
    #[serde(skip)]
    pub life_occupancy: bool,
    #[serde(skip)]
    pub life_damageable: bool,
    #[serde(skip, default = "super::life_state::unit_speed_scale")]
    pub life_speed_scale: f32,
    #[serde(skip)]
    pub life_posture: super::LifeStatePosture,
    /// The current profile declares `assistable`. Like the other stamps it is
    /// derived from the installed profile; only remote retention reads the
    /// replicated copy.
    #[serde(skip)]
    pub assistable: bool,
    /// This pawn's assist progress as helper, 0..1, written by the host and
    /// single-player accumulator every tick. Read through
    /// `player.assistProgress`; never on the wire.
    #[serde(skip)]
    pub assist_progress: f32,
    /// The highest progress among this pawn's helpers, 0..1, written by the
    /// accumulator every tick. `player.assistReceivedProgress` reads 0 while
    /// `assistable` is false. Never on the wire.
    #[serde(skip)]
    pub assist_received_progress: f32,
}

impl PlayerMovementComponent {
    /// Materialize from a descriptor. Where footing ends is authored in
    /// degrees; the precomputed `cos_walkable` spares the runtime a cosine per
    /// tick.
    pub fn from_descriptor(desc: &PlayerMovementDescriptor) -> Self {
        let air_jumps_remaining = desc.air.jumps;

        // Bind the dash value expressions against the validation scope. The same
        // static type table validated these at descriptor declaration, so a bind
        // failure here is unreachable. If one ever occurs, degrade VISIBLY: warn
        // once and materialize with dash disabled rather than panicking in this
        // subsystem path (development_guide.md §6.2). `dash`/`dash_programs` move
        // together — disabling `dash` keeps the empty `dash_programs` consistent.
        let (dash, dash_programs) = match desc.dash.as_ref() {
            None => (None, DashPrograms::default()),
            Some(params) => match DashPrograms::from_dash(params) {
                Ok(programs) => (desc.dash.clone(), programs),
                Err(err) => {
                    log::warn!(
                        "[Movement] dash expression failed to bind ({err}); disabling dash for this descriptor"
                    );
                    (None, DashPrograms::default())
                }
            },
        };
        // Mirror how `air_jumps_remaining` is seeded from `air.jumps`: the
        // air-dash budget starts full at construction, 0 when dash is disabled.
        let air_dashes_remaining = dash.as_ref().map_or(0, |d| d.air_dashes);
        // Slide reuses the crouched capsule. Keep a malformed descriptor from
        // creating a runtime state the movement layer cannot materialize: warn
        // once at the descriptor-to-component boundary and disable slide.
        let slide = if desc.slide.is_some() && desc.crouch.is_none() {
            log::warn!(
                "[Movement] slide tuning requires crouch; disabling slide for this descriptor"
            );
            None
        } else {
            desc.slide.clone()
        };
        // Forgiveness windows materialize here: an absent `forgiveness`
        // sub-object applies the documented engine defaults; a present one
        // already merged per-field defaults at parse time (0 disables a grace).
        let forgiveness = desc.forgiveness.unwrap_or(ForgivenessParams::DEFAULT);
        Self {
            capsule: desc.capsule.clone(),
            ground_params: desc.ground.clone(),
            air: desc.air.clone(),
            fall: desc.fall.clone(),
            dash,
            dash_programs,
            crouch: desc.crouch.clone(),
            slide,
            swim: desc.swim.clone(),
            vault: desc.vault.clone(),
            // View feel is a render-only camera effect: clone the descriptor's
            // tuning verbatim (no transform), mirroring ground/air/fall.
            view_feel: desc.view_feel.clone(),
            sounds: desc.sounds.clone(),
            // Standing reference dimensions: captured from the descriptor's
            // configured capsule before any crouch shrink mutates the live
            // `capsule`. The stand-up resize/probe grow back to these.
            standing_half_height: desc.capsule.half_height,
            standing_eye_height: desc.capsule.eye_height,
            slopes: desc.shared.slopes.clone(),
            spacing_radius: desc.shared.spacing_radius,
            cos_walkable: desc.shared.slopes.cos_footing(),
            ground: GroundRef::Airborne,
            velocity: Vec3::ZERO,
            knockback_velocity: Vec3::ZERO,
            push_velocity: Vec3::ZERO,
            knockback: desc.shared.knockback,
            last_floor_normal: None,
            air_jumps_remaining,
            air_dashes_remaining,
            dash_cooldown_ms: 0.0,
            air_ticks: 0,
            stuck_stop_enabled: desc.stuck_stop_enabled,
            stuck_stop_threshold: desc.stuck_stop_threshold,
            movement_state: MovementState::Normal,
            coyote_ms: forgiveness.coyote_ms,
            jump_buffer_ms: forgiveness.jump_buffer_ms,
            // Seed the player as "freshly grounded": coyote armed (timer 0), no
            // buffer pending, no jump spent. The first airborne stretch then
            // accumulates the coyote timer from a clean state.
            coyote_timer_ms: 0.0,
            jump_buffer_timer_ms: 0.0,
            jump_spent: false,
            swim_reentry_latched: false,
            vault_barred: false,
            teleport: Default::default(),
            life_state: super::UNDECLARED_LIFE_STATE,
            life_state_elapsed_ticks: 0,
            life_state_entry: 0,
            life_counter: 0,
            life_state_table_revision: 0,
            life_movement_abilities: false,
            life_look: false,
            life_fire: false,
            life_switch_weapon: false,
            life_reload: false,
            life_use: false,
            life_touch: false,
            life_occupancy: false,
            life_damageable: false,
            life_speed_scale: 1.0,
            life_posture: super::LifeStatePosture::Stand,
            assistable: false,
            assist_progress: 0.0,
            assist_received_progress: 0.0,
        }
    }

    /// Add a world-space velocity impulse. Failed/non-finite sums leave state intact.
    pub fn add_knockback(&mut self, impulse: Vec3) -> bool {
        let impulse = impulse * self.knockback.scale;
        let velocity = self.velocity + impulse;
        let knockback_velocity = self.knockback_velocity + impulse;
        if !impulse.is_finite()
            || impulse == Vec3::ZERO
            || !velocity.is_finite()
            || !knockback_velocity.is_finite()
            || !velocity.length_squared().is_finite()
            || !knockback_velocity.length_squared().is_finite()
        {
            return false;
        }
        self.velocity = velocity;
        self.knockback_velocity = knockback_velocity;
        if impulse.y > 0.0 && velocity.y > 0.0 {
            // Retain a mover reference until tick can transfer base momentum.
            // World contact has no release state and can be cleared immediately.
            if !matches!(self.ground, GroundRef::Mover(_)) {
                self.set_grounded(false);
            }
            self.last_floor_normal = None;
        }
        true
    }

    /// Directional acceleration/steering available while a shove remains active.
    pub fn knockback_control(&self) -> f32 {
        if self.knockback_velocity != Vec3::ZERO {
            self.knockback.control
        } else {
            1.0
        }
    }

    /// Landing-refresh point: reset every ability budget on floor contact.
    /// Invoked from `tick` after the collision substrate reports floor
    /// contact (`SubstrateResult::hit_floor`). Resets `air_jumps_remaining`,
    /// `air_dashes_remaining` (when dash is enabled), `jump_spent`, and
    /// `coyote_timer_ms`. Future ability budgets hook this same single point
    /// so all charges replenish uniformly on landing.
    pub fn refresh_on_landing(&mut self) {
        self.air_jumps_remaining = self.air.jumps;
        // Air-dash budget refreshes through the same single landing point. When
        // dash is disabled the counter is irrelevant (no dash can consume it).
        if let Some(dash) = &self.dash {
            self.air_dashes_remaining = dash.air_dashes;
        }
        // Input-forgiveness landing refresh: clearing the jump-spent flag and
        // resetting the coyote timer re-arms coyote for the NEXT time the player
        // leaves the ground. The jump buffer is consumed/expired in the tick's
        // edge derivation, not here.
        self.jump_spent = false;
        self.coyote_timer_ms = 0.0;
    }

    /// Whether the live capsule is the standing one. Any other size, shorter or
    /// taller (an authored crouch capsule may be the larger one), still owes a
    /// resize back to standing.
    pub fn capsule_is_standing(&self) -> bool {
        (self.capsule.half_height - self.standing_half_height).abs() <= CAPSULE_SIZE_EPSILON
    }

    /// The state a pawn leaving `Swim` lands in: `Crouching` while its capsule
    /// is not standing size, so released crouch retries the resize through the
    /// ordinary clearance check even after forced posture opens; `Normal`
    /// otherwise. `Normal` never resizes, so a non-standing capsule left there
    /// would keep its size and eye for good.
    pub fn capsule_posture_state(&self) -> MovementState {
        if self.capsule_is_standing() {
            MovementState::Normal
        } else {
            MovementState::Crouching {
                eye_current: self.capsule.eye_height,
            }
        }
    }

    /// Settle swim state on a component rebuilt from a descriptor (hot reload, a
    /// client's tuning rebuild) after the live tick state was carried onto it.
    /// Without a `swim` block the pawn cannot swim, so a carried `Swim` leaves
    /// as a swim exit does: into [`Self::capsule_posture_state`], the drift
    /// layer's vertical part folded into locomotion, the re-entry latch
    /// cleared. `velocity` is total here (protected layers included), so the
    /// fold zeroes only the layer's `y`; total vertical velocity is unchanged.
    /// With a `swim` block nothing changes.
    ///
    /// The state changes with no exit edge: no `swim_ended` (or any other state
    /// edge) is emitted on this path. It only follows a dev-time descriptor swap,
    /// so reactions keyed on the exit never see it.
    pub fn leave_swim_without_swim_block(&mut self) {
        if self.swim.is_some() {
            return;
        }
        if matches!(self.movement_state, MovementState::Swim { .. }) {
            self.movement_state = self.capsule_posture_state();
        }
        self.push_velocity.y = 0.0;
        self.swim_reentry_latched = false;
    }

    /// Settle vault state on a component rebuilt from a descriptor (a client's
    /// tuning rebuild) after the live tick state was carried onto it. Without a
    /// `vault` block a carried `Vault` has no duration to finish against, so it
    /// ends through [`Self::break_off_vault`], as an abort does, but with no
    /// state edge: an abort emits `vault_ended`, this does not.
    pub fn leave_vault_without_vault_block(&mut self) {
        if self.vault.is_none() {
            self.break_off_vault();
        }
    }

    /// Leave `Vault` anywhere but at its exit, from outside a movement tick:
    /// death, or a tuning rebuild or hot reload that drops it. A no-op unless
    /// vaulting. Emits no state edge.
    pub fn break_off_vault(&mut self) {
        if matches!(self.movement_state, MovementState::Vault { .. }) {
            self.settle_broken_vault();
        }
    }

    /// What every early end of a vault leaves behind, in one place so the
    /// movement abort and [`Self::break_off_vault`]'s callers cannot drift:
    /// - `Normal`.
    /// - Base velocity zeroed: kept, the path velocity (the rise can peak
    ///   near 9 m/s) would throw the pawn on. Knockback and drift stay.
    /// - The swim re-entry latch cleared. A swim-entered vault sets it only so
    ///   swim cannot recapture the rise; left set in deep water, it would never
    ///   clear and the pawn could not swim again.
    ///
    /// `velocity` is total here (protected layers included), as between ticks.
    ///
    /// On a moving target the two kinds of caller differ in one way. The
    /// in-tick abort still rides the target's mover that tick, so the
    /// substrate's mover release hands the pawn the mover's velocity. A break
    /// from outside the tick has no mover pose to read and the next tick starts
    /// airborne, so the pawn keeps none of it.
    pub fn settle_broken_vault(&mut self) {
        self.movement_state = MovementState::Normal;
        self.velocity = self.knockback_velocity + self.push_velocity;
        self.swim_reentry_latched = false;
    }

    pub fn is_grounded(&self) -> bool {
        self.ground.is_grounded()
    }

    pub fn set_grounded(&mut self, grounded: bool) {
        self.ground = if grounded {
            GroundRef::World
        } else {
            GroundRef::Airborne
        };
    }
}

// Manual Serialize/Deserialize impls on the descriptor sub-structs are not
// present; derive on this component requires the sub-structs to derive too.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_descriptors::{
        AirParams, CapsuleParams, DashParams, FallParams, ForgivenessParams, GroundParams,
        PlayerMovementDescriptor, SlideParams, SlopeParams, SpeedParams,
    };

    /// Minimal descriptor used by tests that only need a valid materialization
    /// base (no dash, no crouch, no view feel, forgiveness windows zeroed).
    fn minimal_descriptor() -> PlayerMovementDescriptor {
        PlayerMovementDescriptor {
            sounds: None,
            capsule: CapsuleParams {
                radius: 0.4,
                half_height: 0.8,
                eye_height: 0.5,
            },
            ground: GroundParams {
                speed: SpeedParams {
                    walk: 7.0,
                    run: 11.0,
                    crouch: 3.0,
                },
                accel: 10.0,
                step_height: 0.3,
                friction: GroundParams::DEFAULT_FRICTION,
                stop_speed: GroundParams::DEFAULT_STOP_SPEED,
            },
            air: AirParams {
                forward_steer: 0.0,
                accel: 0.7,
                max_control_speed: 0.5,
                bunny_hop: false,
                jumps: 0,
                jump_velocity: 5.5,
                climb_jump_cap: 5.5,
                jump_ceiling: 0.0,
            },
            fall: FallParams {
                terminal_velocity: 40.0,
            },
            shared: SlopeParams::footing_only(45.0).into(),
            stuck_stop_enabled: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_ENABLED,
            stuck_stop_threshold: PlayerMovementDescriptor::DEFAULT_STUCK_STOP_THRESHOLD,
            dash: None,
            forgiveness: Some(ForgivenessParams {
                coyote_ms: 0.0,
                jump_buffer_ms: 0.0,
            }),
            crouch: None,
            slide: None,
            swim: None,
            vault: None,
            view_feel: None,
        }
    }

    #[test]
    fn from_descriptor_disables_dash_when_expression_fails_to_bind() {
        // Degradation-path contract: a post-validation bind failure must never
        // panic. `from_descriptor` must warn once and materialize with dash
        // disabled (`dash == None`, every `DashPrograms` slot `None`).
        //
        // The failure is forced by injecting an unresolvable `Input` node —
        // a name that does not exist in `MovementScope::for_validation` —
        // directly into `boost_speed`, bypassing the declaration-time validator.
        let mut desc = minimal_descriptor();
        desc.dash = Some(DashParams {
            boost_speed: NumberOrIr::Ir(IrNode::Input {
                name: "definitely_not_a_movement_input".into(),
                owner: None,
            }),
            momentum_retention: NumberOrIr::Literal(0.5),
            steer_control: NumberOrIr::Literal(0.3),
            dash_drag: NumberOrIr::Literal(2.0),
            cooldown_ms: NumberOrIr::Literal(100.0),
            air_dashes: 1,
            preserve_vertical: BoolOrIr::Literal(false),
        });

        // Must not panic; must degrade visibly.
        let comp = PlayerMovementComponent::from_descriptor(&desc);
        assert!(
            comp.dash.is_none(),
            "dash must be disabled on bind failure, got {:?}",
            comp.dash
        );
        assert!(comp.dash_programs.boost_speed.is_none());
        assert!(comp.dash_programs.momentum_retention.is_none());
        assert!(comp.dash_programs.steer_control.is_none());
        assert!(comp.dash_programs.dash_drag.is_none());
        assert!(comp.dash_programs.cooldown_ms.is_none());
        assert!(comp.dash_programs.preserve_vertical.is_none());
    }

    #[test]
    fn from_descriptor_disables_slide_without_crouch() {
        let mut desc = minimal_descriptor();
        desc.slide = Some(SlideParams {
            min_speed: 8.0,
            slide_drag: 12.0,
            slope_assist: 1.0,
            steer_rate: 180.0,
            entry_boost: 2.0,
            min_duration_ms: 100.0,
        });

        let component = PlayerMovementComponent::from_descriptor(&desc);

        assert!(
            component.slide.is_none(),
            "slide must degrade to disabled when its required crouch tuning is absent"
        );
    }
}
