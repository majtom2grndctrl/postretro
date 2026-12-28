//! A residency walk's levers: the lead, each pool's size, the play drain cap,
//! the lightmap in-hand cap, the play target slice count, the drain step
//! order and budget, the scale on every price the walk charges, and how a
//! pool changes size (`size_changes`).
//! See: context/lib/rendering_pipeline.md §4

use std::num::{IntErrorKind, NonZeroU64, NonZeroUsize};

use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits};
use postretro_render_cpu::lightmap_pool::{
    LIGHTMAP_BUDGET_STEPS, LightmapBudgetLimits, LightmapBudgetStep, PerPool, PoolKind, StepOrder,
};

use super::modes::ReadsMode;
use crate::lightmap_streaming::controller::LightmapResidencyController;
use crate::session::level_streaming::SessionStreaming;
use postretro_renderer::LIGHTMAP_DRAIN_TIME_BUDGET;

mod size_changes;

pub(super) use size_changes::{CREATION_FRAMES, SizeChangeLevers, WalkGrowth, WalkRegion};

/// The runs to make, in place of the default sweep: see [`parse_pool_layers`].
pub(super) const POOL_LAYERS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_POOL_LAYERS";

/// The leads to run at, in metres, comma-separated, in place of the default
/// sweep: see [`parse_leads`].
pub(super) const LEADS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_LEADS";

/// `bound` in [`POOL_LAYERS_ENV`]: each pool at its id 58 figure, no margin.
const AT_THE_BOUND: &str = "bound";

/// Every run's play drain cap in place of production: see [`parse_drain_cap`].
pub(crate) const DRAIN_CAP_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_DRAIN_CAP";

/// Every run's lightmap in-hand pair byte total in place of production: see
/// [`parse_in_hand_cap`].
pub(crate) const IN_HAND_CAP_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_IN_HAND_CAP";

/// Every run's play target slice count, pinned in place of the size
/// production measures (the slice allotment over the cost a unit, which the
/// walk prices: [`Levers::target_unit_ns`]): see [`parse_slice_count`].
pub(crate) const SLICE_COUNT_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT";

/// Every run's drain step order: `pairs-first` (production) or `room-first`
/// (the order before the frame budget). See [`parse_step_order`].
pub(crate) const STEP_ORDER_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_STEP_ORDER";

/// Every run's priced drain clock: nanoseconds a unit of each budget step,
/// `waiters,cut,placement,room,band,clear`. Over the pinned or measure clock it
/// replaces the prices alone; over the real-time default's lifted budget it
/// needs [`BUDGET_US_ENV`] with it; `lifted` named outright refuses it. See
/// [`resolve_drain_budget`].
pub(crate) const UNIT_NS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_UNIT_NS";

/// The priced clock's budget a drain, in microseconds.
pub(crate) const BUDGET_US_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_BUDGET_US";

/// Every run's drain budget: `pinned` ([`PINNED_DRAIN_BUDGET`], coverage,
/// the completed-reads walk's default), `measure`
/// ([`MEASURE_DRAIN_BUDGET`]) or `lifted` (no time budget, the real-time
/// walk's default). See [`resolve_drain_budget`].
pub(crate) const DRAIN_BUDGET_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET";

/// A positive factor on every price the walk charges: each budget step's and
/// each applied target unit's, so slice sizes move with the budget's cuts.
/// The budget's time stays. See [`parse_price_scale`].
pub(crate) const PRICE_SCALE_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_PRICE_SCALE";

/// The completed-reads walk's pinned clock (P37): each budget unit charged a
/// fixed cost, so the budget cuts and a walk repeats exactly on any machine.
/// The figures are the Measurements in
/// `context/plans/done/streaming-frame-bounds--lightmap-and-probes/plan.md`,
/// *Task 10: step order on the completed-reads walk* (2026-12-20, stress map,
/// release build): ns per unit on that build's lifted pairs-first walk,
/// weighted over the drains where a step took a unit. Waiters 173; the
/// placement steps 1145 (cut pairs, new pairs and band, which that walk timed
/// as one); room holding 778; clearing 100 (nominal: the walk makes no
/// reset). The budget, 9.2 µs, is the lifted walk's median 16 units a drain,
/// halved, at 1145 ns. That run's priced pairs-first walk read 381 late
/// block-frames outside the stream wait.
///
/// Coverage mode (owner, 2026-12-20): the tight clock makes the budget cut,
/// and two runs place and cut alike (P37). Its count gates nothing.
pub(crate) const PINNED_DRAIN_BUDGET: WalkDrainBudget = WalkDrainBudget {
    unit_ns: SLOWER_TARGET_UNIT_NS,
    budget_us: 9.2,
};

/// Each budget step's cost a unit on the slower measured target: the Mac's,
/// in process, from the *Task 10* walk in
/// `context/plans/done/streaming-frame-bounds--lightmap-and-probes/plan.md`, as [`PINNED_DRAIN_BUDGET`]
/// gives them.
const SLOWER_TARGET_UNIT_NS: [u64; LIGHTMAP_BUDGET_STEPS] = [173, 1145, 1145, 778, 1145, 100];

/// Frame-thread nanoseconds the walk charges an applied target unit: the
/// slower measured target's, release build, in process. Method: the stress
/// map's completed-reads walk (`content/dev/maps/stress-pool-compaction.prl`,
/// `POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET=lifted`, its 8 walks at 256 a
/// slice) times the renderer's model applying each play drain's target units
/// on the wall clock (`DrainSteps::target_apply_wall_ns`); the figure is the
/// total time over the total units, about 11.6 million units a run. Three
/// runs read 66.6, 66.1 and 71.8 ns; this is their median, rounded. By walk
/// the cost ran from 31 ns (lead 32 m) to 113 ns (lead 0 m). In the engine
/// the same map reads about 100 ns, and a cold burst several times that, so
/// this prices the walk only and never sizes production's slices.
pub(super) const WALK_NS_PER_TARGET_UNIT: u64 = 67;

/// Measurement mode (owner, 2026-12-20): every unit at the slower target's
/// measured cost, under the renderer's real time budget,
/// [`LIGHTMAP_DRAIN_TIME_BUDGET`], with the real slice allotment (applied
/// target units at [`WALK_NS_PER_TARGET_UNIT`]).
/// Its late block-frames outside the stream wait, as the median of a price
/// sweep ([`PRICE_SCALE_ENV`]), are the brief's walk figure; no single walk
/// decides.
pub(crate) const MEASURE_DRAIN_BUDGET: WalkDrainBudget = WalkDrainBudget {
    unit_ns: SLOWER_TARGET_UNIT_NS,
    budget_us: LIGHTMAP_DRAIN_TIME_BUDGET.as_nanos() as f64 / 1e3,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct Levers {
    pub(super) lead_metres: f32,
    /// A pool's first generation in layers, taken as given. `None` sizes that
    /// pool as the runtime does, from the level's id 58.
    pub(super) pool_layers: PerPool<Option<u32>>,
    /// The play drain cap; `None` is production.
    pub(super) drain_cap: Option<WalkDrainCap>,
    /// The lightmap in-hand total, the band taking half; `None` is
    /// production.
    pub(super) in_hand_cap: Option<WalkInHandCap>,
    /// The target units a play drain's slice carries, pinned; `None` sizes
    /// it from the priced cost a unit, as production does from its clock.
    pub(super) slice_count: Option<WalkSliceCount>,
    /// The drain step order when set; `None` is production's.
    pub(super) step_order: Option<StepOrder>,
    /// The priced drain clock; `None` lifts the budget.
    pub(super) drain_budget: Option<WalkDrainBudget>,
    /// The factor on every price; `None` is 1.
    pub(super) price_scale: Option<WalkPriceScale>,
    pub(super) size_changes: SizeChangeLevers,
}

/// The shipped levers: the run every lever sweep varies one lever from.
pub(super) const DEFAULT_LEVERS: Levers = Levers {
    lead_metres: 16.0,
    pool_layers: PerPool {
        lightmap: None,
        mask: None,
    },
    drain_cap: None,
    in_hand_cap: None,
    slice_count: None,
    step_order: None,
    drain_budget: None,
    price_scale: None,
    size_changes: SizeChangeLevers::UNSET,
};

impl Levers {
    /// The pool sizes this run asked for, lightmap then mask. It names the
    /// request, not the result, so a paired run's label is the same on any bake.
    pub(super) fn pools_label(&self) -> String {
        let figure = |kind: PoolKind| {
            self.pool_layers[kind].map_or_else(|| "id58".to_string(), |layers| layers.to_string())
        };
        format!(
            "pools {}/{}",
            figure(PoolKind::Lightmap),
            figure(PoolKind::Mask)
        )
    }

    /// The run label's drain cap part: empty at production, so an unset run's
    /// label is unchanged.
    pub(super) fn drain_cap_label(&self) -> String {
        self.drain_cap
            .map_or_else(String::new, |cap| format!(" | drain cap {} MiB", cap.mib))
    }

    /// The run label's in-hand cap part: empty at production, so an unset
    /// run's label is unchanged.
    pub(super) fn in_hand_cap_label(&self) -> String {
        self.in_hand_cap
            .map_or_else(String::new, |cap| format!(" | in-hand cap {} MiB", cap.mib))
    }

    /// The run label's slice count part: empty at production, so an unset
    /// run's label is unchanged.
    pub(super) fn slice_count_label(&self) -> String {
        self.slice_count.map_or_else(String::new, |slices| {
            format!(" | slice count {}", slices.count)
        })
    }

    /// The run label's step order and priced clock parts: empty when unset,
    /// so an unset run's label is unchanged.
    pub(super) fn drain_budget_label(&self) -> String {
        let order = self.step_order.map_or_else(String::new, |order| {
            format!(" | order {}", order_name(order))
        });
        let priced = self.drain_budget.map_or_else(String::new, |budget| {
            let units: Vec<String> = budget.unit_ns.iter().map(u64::to_string).collect();
            format!(
                " | priced {} us at {} ns",
                budget.budget_us,
                units.join(",")
            )
        });
        let scale = self.price_scale.map_or_else(String::new, |scale| {
            format!(" | price scale {}", scale.factor)
        });
        order + &priced + &scale
    }

    /// The drain budget's limits, its prices scaled; `None` when lifted.
    pub(super) fn drain_limits(&self) -> Option<LightmapBudgetLimits> {
        let factor = self.price_factor();
        self.drain_budget
            .map(|budget| budget.scaled(factor).limits())
    }

    /// Nanoseconds the mirror charges an applied target unit: the slower
    /// target's measured cost, scaled.
    pub(super) fn target_unit_ns(&self) -> u64 {
        scale_ns(WALK_NS_PER_TARGET_UNIT, self.price_factor())
    }

    fn price_factor(&self) -> f64 {
        self.price_scale.map_or(1.0, |scale| scale.factor)
    }
}

/// `ns` scaled by `factor`, to the nearest whole nanosecond.
fn scale_ns(ns: u64, factor: f64) -> u64 {
    (ns as f64 * factor).round() as u64
}

/// A walk's factor on every price it charges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WalkPriceScale {
    pub(crate) factor: f64,
}

/// The price scale from [`PRICE_SCALE_ENV`], when set.
pub(super) fn price_scale_from_env() -> Result<Option<WalkPriceScale>, String> {
    lever_from_env(PRICE_SCALE_ENV, parse_price_scale)
}

/// A positive finite factor.
pub(crate) fn parse_price_scale(value: &str) -> Result<WalkPriceScale, String> {
    let factor: f64 = value
        .trim()
        .parse()
        .map_err(|_| format!("{PRICE_SCALE_ENV}: {value:?} is not a number"))?;
    if !(factor.is_finite() && factor > 0.0) {
        return Err(format!(
            "{PRICE_SCALE_ENV}: a scale is a positive factor; unset it for 1"
        ));
    }
    Ok(WalkPriceScale { factor })
}

pub(super) fn order_name(order: StepOrder) -> &'static str {
    match order {
        StepOrder::PairsFirst => "pairs-first",
        StepOrder::RoomFirst => "room-first",
    }
}

/// A walk's priced drain clock: each budget step's nanoseconds a unit, and
/// the budget a drain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WalkDrainBudget {
    pub(crate) unit_ns: [u64; LIGHTMAP_BUDGET_STEPS],
    pub(crate) budget_us: f64,
}

impl WalkDrainBudget {
    /// Each price times `factor`, the budget's time unchanged.
    pub(crate) fn scaled(self, factor: f64) -> Self {
        Self {
            unit_ns: self.unit_ns.map(|ns| scale_ns(ns, factor)),
            ..self
        }
    }

    /// The model's limits: the priced clock, the budget and the
    /// production ceilings.
    pub(crate) fn limits(self) -> LightmapBudgetLimits {
        BudgetLimits {
            time: std::time::Duration::from_secs_f64(self.budget_us / 1e6),
            clock: BudgetClock::UnitPriced(self.unit_ns),
            ceilings: LightmapBudgetStep::CEILINGS,
        }
    }
}

/// The step order from [`STEP_ORDER_ENV`], when set.
pub(super) fn step_order_from_env() -> Result<Option<StepOrder>, String> {
    match std::env::var(STEP_ORDER_ENV) {
        Ok(value) => parse_step_order(&value).map(Some),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(why) => Err(format!("{STEP_ORDER_ENV}: {why}")),
    }
}

pub(crate) fn parse_step_order(value: &str) -> Result<StepOrder, String> {
    match value.trim() {
        "pairs-first" => Ok(StepOrder::PairsFirst),
        "room-first" => Ok(StepOrder::RoomFirst),
        other => Err(format!(
            "{STEP_ORDER_ENV}: {other:?} is neither pairs-first nor room-first"
        )),
    }
}

/// The drain budget for a walk in `reads`, from [`DRAIN_BUDGET_ENV`],
/// [`UNIT_NS_ENV`] and [`BUDGET_US_ENV`]: see [`resolve_drain_budget`].
pub(super) fn drain_budget_from_env(reads: ReadsMode) -> Result<Option<WalkDrainBudget>, String> {
    let read = |env: &str| match std::env::var(env) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(why) => Err(format!("{env}: {why}")),
    };
    resolve_drain_budget(
        reads,
        read(DRAIN_BUDGET_ENV)?.as_deref(),
        read(UNIT_NS_ENV)?.as_deref(),
        read(BUDGET_US_ENV)?.as_deref(),
    )
}

/// A walk's drain budget. The completed-reads walk runs pinned by default,
/// [`PINNED_DRAIN_BUDGET`], so its budget cuts and it repeats exactly; the
/// real-time walk races disk reads, is exempt (P37), and runs lifted by
/// default. `mode` (`pinned`, `measure` or `lifted`) overrides either
/// default; `measure` is [`MEASURE_DRAIN_BUDGET`]. Over the pinned or the
/// measure clock, `units` replaces its prices and `budget` its time, each
/// alone; with the budget lifted they price a clock only together, and
/// `lifted` named outright takes neither.
pub(super) fn resolve_drain_budget(
    reads: ReadsMode,
    mode: Option<&str>,
    units: Option<&str>,
    budget: Option<&str>,
) -> Result<Option<WalkDrainBudget>, String> {
    let base = match mode.map(str::trim) {
        None => (reads == ReadsMode::CompletedReads).then_some(PINNED_DRAIN_BUDGET),
        Some("pinned") => Some(PINNED_DRAIN_BUDGET),
        Some("measure") => Some(MEASURE_DRAIN_BUDGET),
        Some("lifted") => {
            if units.is_some() || budget.is_some() {
                return Err(format!(
                    "{DRAIN_BUDGET_ENV}=lifted takes neither {UNIT_NS_ENV} nor {BUDGET_US_ENV}"
                ));
            }
            None
        }
        Some(other) => {
            return Err(format!(
                "{DRAIN_BUDGET_ENV}: {other:?} is none of pinned, measure and lifted"
            ));
        }
    };
    if let Some(base) = base {
        return Ok(Some(WalkDrainBudget {
            unit_ns: units.map_or(Ok(base.unit_ns), parse_unit_ns)?,
            budget_us: budget.map_or(Ok(base.budget_us), parse_budget_us)?,
        }));
    }
    match (units, budget) {
        (None, None) => Ok(None),
        (Some(units), Some(budget)) => parse_drain_budget(units, budget).map(Some),
        _ => Err(format!(
            "{UNIT_NS_ENV} and {BUDGET_US_ENV} go together over a lifted budget"
        )),
    }
}

/// Six whole nanosecond prices and a positive budget in microseconds.
pub(crate) fn parse_drain_budget(units: &str, budget: &str) -> Result<WalkDrainBudget, String> {
    Ok(WalkDrainBudget {
        unit_ns: parse_unit_ns(units)?,
        budget_us: parse_budget_us(budget)?,
    })
}

/// Six whole nanosecond prices, `waiters,cut,placement,room,band,clear`.
fn parse_unit_ns(units: &str) -> Result<[u64; LIGHTMAP_BUDGET_STEPS], String> {
    let prices: Vec<u64> = units
        .split(',')
        .map(|price| {
            price
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("{UNIT_NS_ENV}: {price:?} is not whole nanoseconds"))
        })
        .collect::<Result<_, _>>()?;
    prices
        .try_into()
        .map_err(|_| format!("{UNIT_NS_ENV}: six prices, waiters,cut,placement,room,band,clear"))
}

/// A positive budget in microseconds.
fn parse_budget_us(budget: &str) -> Result<f64, String> {
    let budget_us: f64 = budget
        .trim()
        .parse()
        .map_err(|_| format!("{BUDGET_US_ENV}: {budget:?} is not a number"))?;
    if !(budget_us.is_finite() && budget_us > 0.0) {
        return Err(format!("{BUDGET_US_ENV}: a budget is positive"));
    }
    Ok(budget_us)
}

/// A walk's play drain cap: the MiB asked for and the whole bytes it applies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WalkDrainCap {
    pub(crate) mib: f64,
    pub(crate) bytes: NonZeroU64,
}

impl WalkDrainCap {
    /// Sets `streaming`'s play cap override, the seam the dev-tools slider sets.
    pub(crate) fn apply(self, streaming: &mut SessionStreaming) {
        streaming.set_play_drain_cap_override(Some(self.bytes));
    }
}

/// A walk's lightmap in-hand cap: the MiB asked for and the whole bytes it
/// applies to the total; the band takes half, as in production.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WalkInHandCap {
    pub(crate) mib: f64,
    pub(crate) bytes: NonZeroU64,
}

impl WalkInHandCap {
    /// Sets `controller`'s in-hand total and its band half.
    pub(crate) fn apply(self, controller: &mut LightmapResidencyController) {
        controller.set_in_hand_cap_override(Some(self.bytes.get()));
    }
}

/// A walk's play target slice count: the units a play drain's slice carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WalkSliceCount {
    pub(crate) count: NonZeroUsize,
}

impl WalkSliceCount {
    /// Sets `controller`'s play slice count; settling still sends every unit.
    pub(crate) fn apply(self, controller: &mut LightmapResidencyController) {
        controller.set_play_slice_count(self.count);
    }
}

/// The play target slice count from [`SLICE_COUNT_ENV`], when set.
pub(super) fn slice_count_from_env() -> Result<Option<WalkSliceCount>, String> {
    lever_from_env(SLICE_COUNT_ENV, parse_slice_count)
}

/// A positive whole count of target units.
pub(crate) fn parse_slice_count(value: &str) -> Result<WalkSliceCount, String> {
    let count = value
        .trim()
        .parse::<usize>()
        .map_err(|why| match why.kind() {
            IntErrorKind::PosOverflow => format!("{SLICE_COUNT_ENV}: {value:?} is too large"),
            _ => format!("{SLICE_COUNT_ENV}: {value:?} is not a positive whole number"),
        })?;
    let count = NonZeroUsize::new(count).ok_or_else(|| {
        format!("{SLICE_COUNT_ENV}: a zero count sends no target unit; unset it for production")
    })?;
    Ok(WalkSliceCount { count })
}

/// The play drain cap from [`DRAIN_CAP_ENV`], when set.
pub(super) fn drain_cap_from_env() -> Result<Option<WalkDrainCap>, String> {
    lever_from_env(DRAIN_CAP_ENV, parse_drain_cap)
}

/// The lightmap in-hand cap from [`IN_HAND_CAP_ENV`], when set.
pub(super) fn in_hand_cap_from_env() -> Result<Option<WalkInHandCap>, String> {
    lever_from_env(IN_HAND_CAP_ENV, parse_in_hand_cap)
}

/// `env` through `parse` when set; `None` when unset.
fn lever_from_env<T>(env: &str, parse: fn(&str) -> Result<T, String>) -> Result<Option<T>, String> {
    match std::env::var(env) {
        Ok(value) => parse(&value).map(Some),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(why) => Err(format!("{env}: {why}")),
    }
}

/// A play drain cap: see [`parse_mib`].
pub(crate) fn parse_drain_cap(value: &str) -> Result<WalkDrainCap, String> {
    let (mib, bytes) = parse_mib(
        DRAIN_CAP_ENV,
        value,
        "a zero cap admits only each drain's first item; unset it for production",
    )?;
    Ok(WalkDrainCap { mib, bytes })
}

/// A lightmap in-hand total: see [`parse_mib`].
pub(crate) fn parse_in_hand_cap(value: &str) -> Result<WalkInHandCap, String> {
    let (mib, bytes) = parse_mib(
        IN_HAND_CAP_ENV,
        value,
        "a zero cap holds only one read in hand; unset it for production",
    )?;
    Ok(WalkInHandCap { mib, bytes })
}

/// `env`'s value through the slider seed's parser: see
/// [`parse_cap_mib`](crate::session::level_streaming::parse_cap_mib).
fn parse_mib(env: &str, value: &str, zero_why: &str) -> Result<(f64, NonZeroU64), String> {
    crate::session::level_streaming::parse_cap_mib(env, value, zero_why)
}

/// The levers every walk run takes from the environment over its own: see
/// the module header of `walk_measurement` for each.
#[derive(Debug, Clone, Copy)]
pub(super) struct EnvLevers {
    drain_cap: Option<WalkDrainCap>,
    in_hand_cap: Option<WalkInHandCap>,
    slice_count: Option<WalkSliceCount>,
    step_order: Option<StepOrder>,
    drain_budget: Option<WalkDrainBudget>,
    price_scale: Option<WalkPriceScale>,
    size_changes: SizeChangeLevers,
}

impl EnvLevers {
    /// Every lever's variable for a walk in `reads`, printing what each run
    /// takes. A refused value panics with its variable's name.
    pub(super) fn read(reads: ReadsMode) -> Self {
        let levers = Self::try_read(reads).unwrap_or_else(|why| panic!("{why}"));
        levers.print();
        levers
    }

    fn try_read(reads: ReadsMode) -> Result<Self, String> {
        Ok(Self {
            drain_cap: drain_cap_from_env()?,
            in_hand_cap: in_hand_cap_from_env()?,
            slice_count: slice_count_from_env()?,
            step_order: step_order_from_env()?,
            drain_budget: drain_budget_from_env(reads)?,
            price_scale: price_scale_from_env()?,
            size_changes: SizeChangeLevers::from_env()?,
        })
    }

    fn print(&self) {
        match self.drain_cap {
            Some(cap) => println!(
                "play drain cap: {} MiB ({} bytes) in every walk run; the spawn step admits at \
                 this cap, the walk has no settling",
                cap.mib, cap.bytes
            ),
            None => println!("play drain cap: production"),
        }
        match self.in_hand_cap {
            Some(cap) => println!(
                "lightmap in-hand cap: {} MiB ({} bytes) in every run, the band half of it",
                cap.mib, cap.bytes
            ),
            None => println!("lightmap in-hand cap: production"),
        }
        match self.slice_count {
            Some(slices) => println!(
                "lightmap play slice count: {} target units in every run",
                slices.count
            ),
            None => println!(
                "lightmap play slice count: measured, the allotment over the priced cost a unit"
            ),
        }
        match self.drain_budget {
            Some(budget) => println!(
                "lightmap drain budget: {} us on a priced clock, {:?} ns a unit \
                 (waiters, cut, placement, room, band, clear){}",
                budget.budget_us,
                budget.unit_ns,
                if budget == PINNED_DRAIN_BUDGET {
                    ", pinned (coverage)"
                } else if budget == MEASURE_DRAIN_BUDGET {
                    ", measure"
                } else {
                    ""
                }
            ),
            None => println!("lightmap drain budget: lifted"),
        }
        match self.price_scale {
            Some(scale) => println!(
                "walk price scale: {} on every budget unit and applied target unit",
                scale.factor
            ),
            None => println!("walk price scale: 1"),
        }
        self.size_changes.print();
    }

    /// `config` with these levers in place of its own.
    pub(super) fn apply_to(&self, config: &mut Levers) {
        config.drain_cap = self.drain_cap;
        config.in_hand_cap = self.in_hand_cap;
        config.slice_count = self.slice_count;
        config.step_order = self.step_order;
        config.drain_budget = self.drain_budget;
        config.price_scale = self.price_scale;
        config.size_changes = self.size_changes;
    }
}

/// Each run's pool sizes from a comma-separated list. A run is `LIGHTMAP/MASK`
/// in layers: `34/15`. Either figure may be left out to take that pool's size
/// from id 58, so `30` and `30/` set the lightmap pool alone and `/15` the mask
/// pool alone. `bound` is both pools at their stored `bound`, with no margin.
pub(super) fn parse_pool_layers(
    list: &str,
    bound: PerPool<u32>,
) -> Result<Vec<PerPool<Option<u32>>>, String> {
    list.split(',')
        .map(|run| {
            let run = run.trim();
            if run == AT_THE_BOUND {
                return Ok(bound.map(Some));
            }
            let (lightmap, mask) = run.split_once('/').unwrap_or((run, ""));
            Ok(PerPool {
                lightmap: pool_figure(lightmap)
                    .map_err(|why| format!("{POOL_LAYERS_ENV} run {run:?}: {why}"))?,
                mask: pool_figure(mask)
                    .map_err(|why| format!("{POOL_LAYERS_ENV} run {run:?}: {why}"))?,
            })
        })
        .collect()
}

/// Each run's lead: a comma-separated list of metres, none negative.
pub(super) fn parse_leads(list: &str) -> Result<Vec<f32>, String> {
    list.split(',')
        .map(|lead| match lead.trim().parse::<f32>() {
            Ok(metres) if metres.is_finite() && metres >= 0.0 => Ok(metres),
            _ => Err(format!("{LEADS_ENV}: {lead:?} is not a lead in metres")),
        })
        .collect()
}

fn pool_figure(figure: &str) -> Result<Option<u32>, String> {
    let figure = figure.trim();
    if figure.is_empty() {
        return Ok(None);
    }
    match figure.parse() {
        Ok(0) => Err("a pool holds at least one layer".to_string()),
        Ok(layers) => Ok(Some(layers)),
        Err(_) => Err(format!("{figure:?} is not a layer count")),
    }
}

#[cfg(test)]
mod tests;
