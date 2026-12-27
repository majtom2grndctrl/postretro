//! Synchronous effects seam injected into enemy-AI policy during one simulation tick.
//! See: context/lib/development_guide.md §Workspace · context/lib/entity_model.md §7c

use postretro_entities::components::health::DamageContext;
use std::cell::RefCell;

use postretro_entities::{
    EntityId, EntityRegistry, EntityTypeDescriptor, FactionRegistry, FactionSentimentState,
    LiveFriendlyFire,
};
use postretro_foundation::DamagePayload;
use postretro_physics::collision::CollisionWorld;

use crate::emission::WeaponEmission;
use crate::nav::NavGraph;
use crate::sim::strike_stage::StrikeWorld;
use crate::sim::{EnemyProjectilePresentationSpawn, ProjectileSource, spawn_projectile};
use crate::weapon::ProjectileLaunch;

/// Effects AI may apply synchronously while publishing one tick's outcomes.
pub trait AiHost {
    /// Materialize one projectile completely before returning its id.
    ///
    /// `Some(id)` means the entity and all gameplay components described by
    /// `launch` are live in `registry`. `None` means materialization failed and
    /// the registry is unchanged: no partial entity, presentation spawn, attack
    /// event, or caller-side shot/cooldown commit may be inferred from failure.
    fn spawn_projectile(
        &mut self,
        registry: &mut EntityRegistry,
        owner_pawn: EntityId,
        owner_weapon: EntityId,
        launch: ProjectileLaunch,
        source: ProjectileSource,
    ) -> Option<EntityId>;

    /// Land a contact strike synchronously through the allegiance gate, read
    /// for `context.attacker`'s faction now, and the contextual health
    /// chokepoint. Every later host call in this AI batch must observe the
    /// resulting health and lifecycle state. A strike the row reduces to
    /// nothing still counts as a fired attack: the swing happens (cooldown,
    /// count and cue commit) and only its hit is a non-event.
    fn apply_contact_damage(
        &mut self,
        registry: &mut EntityRegistry,
        target: EntityId,
        payload: &DamagePayload,
        context: DamageContext,
    );

    /// Observe whether `entity` must reject further same-batch AI outcomes.
    ///
    /// Quiescent means depleted health or a committed terminal lifecycle effect;
    /// it is observable immediately after [`Self::apply_damage`] and after an
    /// inline impact callback mutates lifecycle state.
    fn is_quiescent(&self, registry: &EntityRegistry, entity: EntityId) -> bool;

    /// Complete impact dispatch inline before returning. Any health, despawn,
    /// recovery, or sentiment writes are visible to the next AI outcome.
    fn on_impact(&mut self, registry: &mut EntityRegistry);

    /// Some NPC's swing has its hit window open this tick: ask for this tick's
    /// [`AiStep::Sweep`] once every body has moved.
    fn open_strikes(&mut self);

    /// An NPC's swing struck this tick, `impact` its cue.
    fn strike_landed(&mut self, impact: WeaponEmission);
}

/// One call of the AI runner within a tick.
pub enum AiStep<'a> {
    /// The AI stage: every scheduled brain decides and acts.
    Act(AiTickInputs<'a>),
    /// Sweep the swings whose window is open against bodies as they stand,
    /// after steering and the movers' blocking pass. Only on a tick whose
    /// [`Self::Act`] called [`AiHost::open_strikes`].
    Sweep(StrikeWorld<'a>),
}

/// For the test-only duplicate-crate bridge, which cannot name this enum.
#[cfg(feature = "test-support")]
impl<'a> AiStep<'a> {
    pub fn act(self) -> Result<AiTickInputs<'a>, StrikeWorld<'a>> {
        match self {
            Self::Act(inputs) => Ok(inputs),
            Self::Sweep(world) => Err(world),
        }
    }
}

/// Borrowed world data read by one host-side AI tick.
///
/// The descriptor slice and its generation are one snapshot: callers must
/// obtain both from the same data-registry borrow. Keeping the world data
/// borrowed makes this a stack-only view with no per-tick allocation or
/// ownership transfer.
pub struct AiTickInputs<'a> {
    pub nav_graph: Option<&'a NavGraph>,
    /// Live mover state: gates for routes, poses for combat slot placement.
    pub mover_nav: crate::nav::MoverNav<'a>,
    pub collision_world: Option<&'a CollisionWorld>,
    pub descriptors: &'a [EntityTypeDescriptor],
    pub descriptor_generation: u64,
    /// Immutable manifest baseline from the same snapshot as descriptors.
    pub factions: &'a FactionRegistry,
    /// Engine-owned live sentiment state, borrowed only inside AI compute.
    pub faction_sentiment: &'a RefCell<FactionSentimentState>,
    /// Every loaded model's clips, for an enemy's clip clock: durations and
    /// clip events. `None` leaves every clip unresolved: `at` attacks fire as
    /// without `at`, and a non-looping state reads `brain.animationDone` true.
    pub clips: Option<&'a crate::scripting_systems::hit_zones::HitZoneStore>,
    /// The tick's stage frame, so AI reports its sub-stages under `sim_ai`
    /// (`rendering_pipeline.md` §12). `None` records nothing.
    pub cpu: Option<&'a AiStageFrame>,
    /// Which brains run this tick and which the AI tick schedule skips.
    pub schedule: AiSchedule<'a>,
}

/// What one brain's AI does this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiRun {
    /// It runs, its clocks advancing by every tick since its last run.
    Run,
    /// A dormant run: its whole tick at once, its clocks advancing by every
    /// tick since its last run. It decides only when `decide` is set, on every
    /// fourth dormant run, not on its 15 Hz phase.
    RunDormant { decide: bool },
    /// The schedule skips it: it stays in the AI set, keeps its attack turns,
    /// request and wait clock, and runs nothing.
    Skip,
}

/// The AI tick schedule's answer for each brain. A lookup answers the same
/// whenever it is asked within a tick. Every brain not scheduled runs every
/// tick.
#[derive(Clone, Copy, Default)]
pub struct AiSchedule<'a> {
    schedule: Option<&'a dyn Fn(postretro_entities::EntityId) -> AiRun>,
}

impl<'a> AiSchedule<'a> {
    /// Every brain runs every tick.
    pub const EVERY_TICK: AiSchedule<'static> = AiSchedule { schedule: None };

    pub fn scheduled(schedule: &'a dyn Fn(postretro_entities::EntityId) -> AiRun) -> Self {
        Self {
            schedule: Some(schedule),
        }
    }

    pub fn run(&self, id: postretro_entities::EntityId) -> AiRun {
        self.schedule.map_or(AiRun::Run, |schedule| schedule(id))
    }
}

/// The sim tick's stage frame as AI sees it.
pub type AiStageFrame = postretro_stage_timing::StageFrame<crate::sim::cpu_stages::SimStage>;

/// Time `stage` until the returned guard drops; a no-op without a frame.
pub fn ai_stage(
    cpu: Option<&AiStageFrame>,
    stage: crate::sim::cpu_stages::SimStage,
) -> Option<postretro_stage_timing::StageScope<'_, crate::sim::cpu_stages::SimStage>> {
    cpu.map(|cpu| cpu.scope(stage))
}

/// Finalized host-only output from exactly one AI stage invocation.
///
/// `events` contains only named events committed by successful outcomes during
/// this invocation. `projectile_spawns` contains exactly the successfully
/// materialized enemy projectiles that require presentation, in commit order;
/// failed spawn attempts appear in neither collection. Once returned, the host
/// has completed all synchronous damage and impact work for those outcomes.
#[derive(Default)]
pub struct AiTickResult {
    /// Every enemy event this tick, each on its enemy with the descriptor
    /// identity its sounds resolve from.
    pub events: Vec<postretro_entities::AiEmission>,
    pub projectile_spawns: Vec<EnemyProjectilePresentationSpawn>,
}

/// Bridge only for the duplicate sim crate identity compiled by sim's own
/// dev-dependency cycle through `postretro-ai`. Production runners return
/// `AiTickResult` directly and never allocate or rebuild projectile output.
#[cfg(any(test, feature = "test-support"))]
impl From<(Vec<postretro_entities::AiEmission>, Vec<(EntityId, String)>)> for AiTickResult {
    fn from(
        (events, projectile_spawns): (Vec<postretro_entities::AiEmission>, Vec<(EntityId, String)>),
    ) -> Self {
        Self {
            events,
            projectile_spawns: projectile_spawns
                .into_iter()
                .map(
                    |(projectile, descriptor_class)| EnemyProjectilePresentationSpawn {
                        projectile,
                        descriptor_class,
                    },
                )
                .collect(),
        }
    }
}

/// Production adapter used by the fixed-tick simulation seam.
pub struct SimAiHost<'a> {
    friendly_fire: LiveFriendlyFire<'a>,
    on_impact: &'a mut dyn FnMut(&mut EntityRegistry),
    strikes_open: bool,
    strike_impacts: Vec<WeaponEmission>,
}

impl<'a> SimAiHost<'a> {
    fn from_callback(
        friendly_fire: LiveFriendlyFire<'a>,
        on_impact: &'a mut impl FnMut(&mut EntityRegistry),
    ) -> Self {
        Self {
            friendly_fire,
            on_impact,
            strikes_open: false,
            strike_impacts: Vec::new(),
        }
    }

    /// Whether this tick's AI left a swing's hit window open.
    pub fn strikes_open(&self) -> bool {
        self.strikes_open
    }

    /// The impact cues of the swings that landed, in the order they did.
    pub fn into_strike_impacts(self) -> Vec<WeaponEmission> {
        self.strike_impacts
    }

    /// `friendly_fire` is the tick's table, which contact strikes read.
    #[cfg(feature = "test-support")]
    pub fn new(
        friendly_fire: LiveFriendlyFire<'a>,
        on_impact: &'a mut impl FnMut(&mut EntityRegistry),
    ) -> Self {
        Self::from_callback(friendly_fire, on_impact)
    }

    #[cfg(not(feature = "test-support"))]
    pub(crate) fn new(
        friendly_fire: LiveFriendlyFire<'a>,
        on_impact: &'a mut impl FnMut(&mut EntityRegistry),
    ) -> Self {
        Self::from_callback(friendly_fire, on_impact)
    }

    fn invoke_on_impact(&mut self, registry: &mut EntityRegistry) {
        (self.on_impact)(registry);
    }

    /// Forward impact work across the test-only duplicate-crate bridge.
    #[cfg(feature = "test-support")]
    pub fn on_impact(&mut self, registry: &mut EntityRegistry) {
        self.invoke_on_impact(registry);
    }

    /// Forward an open swing, and what one struck, across the same bridge.
    #[cfg(feature = "test-support")]
    pub fn forward_strikes(&mut self, open: bool, impacts: Vec<WeaponEmission>) {
        self.strikes_open |= open;
        self.strike_impacts.extend(impacts);
    }

    /// The tick's table, for the test-only duplicate-crate bridge.
    #[cfg(feature = "test-support")]
    pub fn friendly_fire(&self) -> LiveFriendlyFire<'a> {
        self.friendly_fire
    }
}

impl AiHost for SimAiHost<'_> {
    fn spawn_projectile(
        &mut self,
        registry: &mut EntityRegistry,
        owner_pawn: EntityId,
        owner_weapon: EntityId,
        launch: ProjectileLaunch,
        source: ProjectileSource,
    ) -> Option<EntityId> {
        spawn_projectile(registry, owner_pawn, owner_weapon, launch, None, source)
    }

    fn apply_contact_damage(
        &mut self,
        registry: &mut EntityRegistry,
        target: EntityId,
        payload: &DamagePayload,
        context: DamageContext,
    ) {
        let stamp = context.attacker.and_then(|attacker| {
            crate::sim::allegiance::AllegianceStamp::current(registry, attacker)
        });
        crate::sim::allegiance::apply_gated_damage(
            registry,
            self.friendly_fire,
            stamp,
            target,
            payload,
            context,
        );
    }

    fn is_quiescent(&self, registry: &EntityRegistry, entity: EntityId) -> bool {
        crate::sim::player_life::ai_is_quiescent(registry, entity)
    }

    fn on_impact(&mut self, registry: &mut EntityRegistry) {
        self.invoke_on_impact(registry);
    }

    fn open_strikes(&mut self) {
        self.strikes_open = true;
    }

    fn strike_landed(&mut self, impact: WeaponEmission) {
        self.strike_impacts.push(impact);
    }
}
