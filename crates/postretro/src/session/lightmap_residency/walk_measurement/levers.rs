//! A residency walk's levers: the lead, each pool's size, the play drain cap
//! and the lightmap in-hand cap.
//! See: context/lib/rendering_pipeline.md §4

use std::num::NonZeroU64;

use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits};
use postretro_render_cpu::lightmap_pool::{
    LIGHTMAP_BUDGET_STEPS, LightmapBudgetLimits, LightmapBudgetStep, PerPool, PoolKind, StepOrder,
};

use super::modes::ReadsMode;
use crate::lightmap_streaming::controller::LightmapResidencyController;
use crate::session::level_streaming::LevelStreaming;

/// The runs to make, in place of the default sweep: see [`parse_pool_layers`].
pub(super) const POOL_LAYERS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_POOL_LAYERS";

/// `bound` in [`POOL_LAYERS_ENV`]: each pool at its id 58 figure, no margin.
const AT_THE_BOUND: &str = "bound";

/// Every run's play drain cap in place of production: see [`parse_drain_cap`].
pub(crate) const DRAIN_CAP_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_DRAIN_CAP";

/// Every run's lightmap in-hand pair byte total in place of production: see
/// [`parse_in_hand_cap`].
pub(crate) const IN_HAND_CAP_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_IN_HAND_CAP";

/// Every run's drain step order: `pairs-first` (production) or `room-first`
/// (the order before the frame budget). See [`parse_step_order`].
pub(crate) const STEP_ORDER_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_STEP_ORDER";

/// Every run's priced drain clock: nanoseconds a unit of each budget step,
/// `waiters,cut,placement,room,band,clear`. Over the pinned clock it replaces
/// the prices alone; with the budget lifted it needs [`BUDGET_US_ENV`]. See
/// [`resolve_drain_budget`].
pub(crate) const UNIT_NS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_UNIT_NS";

/// The priced clock's budget a drain, in microseconds.
pub(crate) const BUDGET_US_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_BUDGET_US";

/// Every run's drain budget: `pinned` ([`PINNED_DRAIN_BUDGET`], the
/// completed-reads walk's default) or `lifted` (no time budget, the
/// real-time walk's default). See [`resolve_drain_budget`].
pub(crate) const DRAIN_BUDGET_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET";

/// The completed-reads walk's pinned clock (P37): each budget unit charged a
/// fixed cost, so the budget cuts and a walk repeats exactly on any machine.
/// The figures are plan.md's Measurements, *Task 10: step order on the
/// completed-reads walk* (2026-12-20, stress map, release build): ns per unit
/// on that build's lifted pairs-first walk, weighted over the drains where a
/// step took a unit. Waiters 173; the placement steps 1145 (cut pairs, new
/// pairs and band, which that walk timed as one); room holding 778; clearing
/// 100 (nominal: the walk makes no reset). The budget, 9.2 µs, is the lifted
/// walk's median 16 units a drain, halved, at 1145 ns. That run's priced
/// pairs-first walk read 381 late block-frames outside the stream wait.
pub(crate) const PINNED_DRAIN_BUDGET: WalkDrainBudget = WalkDrainBudget {
    unit_ns: [173, 1145, 1145, 778, 1145, 100],
    budget_us: 9.2,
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
    /// The drain step order when set; `None` is production's.
    pub(super) step_order: Option<StepOrder>,
    /// The priced drain clock; `None` lifts the budget.
    pub(super) drain_budget: Option<WalkDrainBudget>,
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
    step_order: None,
    drain_budget: None,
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
        order + &priced
    }
}

fn order_name(order: StepOrder) -> &'static str {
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
/// default. `mode` (`pinned` or `lifted`) overrides either default. Over the
/// pinned clock, `units` replaces its prices and `budget` its time, each
/// alone; with the budget lifted they price a clock only together, and
/// `lifted` named outright takes neither.
pub(super) fn resolve_drain_budget(
    reads: ReadsMode,
    mode: Option<&str>,
    units: Option<&str>,
    budget: Option<&str>,
) -> Result<Option<WalkDrainBudget>, String> {
    let pinned = match mode.map(str::trim) {
        None => reads == ReadsMode::CompletedReads,
        Some("pinned") => true,
        Some("lifted") => {
            if units.is_some() || budget.is_some() {
                return Err(format!(
                    "{DRAIN_BUDGET_ENV}=lifted takes neither {UNIT_NS_ENV} nor {BUDGET_US_ENV}"
                ));
            }
            false
        }
        Some(other) => {
            return Err(format!(
                "{DRAIN_BUDGET_ENV}: {other:?} is neither pinned nor lifted"
            ));
        }
    };
    if pinned {
        return Ok(Some(WalkDrainBudget {
            unit_ns: units.map_or(Ok(PINNED_DRAIN_BUDGET.unit_ns), parse_unit_ns)?,
            budget_us: budget.map_or(Ok(PINNED_DRAIN_BUDGET.budget_us), parse_budget_us)?,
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
    /// Sets `level`'s play cap override, the seam the dev-tools slider sets.
    pub(crate) fn apply(self, level: &mut LevelStreaming) {
        level.set_play_drain_cap_override(Some(self.bytes));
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

/// The play drain cap from [`DRAIN_CAP_ENV`], when set.
pub(super) fn drain_cap_from_env() -> Result<Option<WalkDrainCap>, String> {
    mib_from_env(DRAIN_CAP_ENV, parse_drain_cap)
}

/// The lightmap in-hand cap from [`IN_HAND_CAP_ENV`], when set.
pub(super) fn in_hand_cap_from_env() -> Result<Option<WalkInHandCap>, String> {
    mib_from_env(IN_HAND_CAP_ENV, parse_in_hand_cap)
}

/// `env` through `parse` when set; `None` when unset.
fn mib_from_env<T>(env: &str, parse: fn(&str) -> Result<T, String>) -> Result<Option<T>, String> {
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
mod tests {
    use super::*;

    const BOUND: PerPool<u32> = PerPool {
        lightmap: 27,
        mask: 12,
    };

    fn pools(lightmap: Option<u32>, mask: Option<u32>) -> PerPool<Option<u32>> {
        PerPool { lightmap, mask }
    }

    // A sweep can name each pool apart, and one pool alone.
    #[test]
    fn pool_layers_list_sets_each_pool_apart_and_leaves_the_rest_to_id_58() {
        assert_eq!(
            parse_pool_layers("34/15, 30, 28/, /15, bound", BOUND).unwrap(),
            [
                pools(Some(34), Some(15)),
                pools(Some(30), None),
                pools(Some(28), None),
                pools(None, Some(15)),
                pools(Some(27), Some(12)),
            ]
        );
    }

    #[test]
    fn pool_layers_list_refuses_a_zero_or_unreadable_figure_by_name() {
        for list in ["0/15", "34/0", "many", "34/15/2"] {
            let why = parse_pool_layers(list, BOUND).unwrap_err();
            assert!(why.contains(POOL_LAYERS_ENV), "{why}");
        }
    }

    #[test]
    fn run_label_names_what_each_pool_asked_for() {
        assert_eq!(DEFAULT_LEVERS.pools_label(), "pools id58/id58");
        let levers = Levers {
            pool_layers: pools(Some(30), None),
            ..DEFAULT_LEVERS
        };
        assert_eq!(levers.pools_label(), "pools 30/id58");
    }

    #[test]
    fn drain_cap_accepts_positive_mib_as_whole_bytes() {
        for (value, bytes) in [
            ("8", 8 << 20),
            ("4", 4 << 20),
            ("16", 16 << 20),
            (" 0.5 ", 512 << 10),
            ("2.25", (2 << 20) + (256 << 10)),
        ] {
            let cap = parse_drain_cap(value).unwrap();
            assert_eq!(cap.bytes.get(), bytes, "{value}");
        }
        assert_eq!(parse_drain_cap("16").unwrap().mib, 16.0);
    }

    /// Every value either cap refuses, with the reason its refusal names.
    const REFUSED: [(&str, &str); 12] = [
        ("0", "zero cap"),
        ("0.0", "zero cap"),
        ("-0", "zero cap"),
        ("-4", "positive"),
        ("", "not a number"),
        ("eight", "not a number"),
        ("8MiB", "not a number"),
        ("inf", "not a number"),
        ("NaN", "not a number"),
        ("1e300", "too large"),
        ("17592186044416", "too large"),
        ("1e-12", "rounds to zero"),
    ];

    #[test]
    fn drain_cap_refuses_zero_negative_non_numbers_and_overflow_by_name() {
        for (value, why) in REFUSED {
            let refusal = parse_drain_cap(value).unwrap_err();
            assert!(
                refusal.contains(DRAIN_CAP_ENV) && refusal.contains(why),
                "{value:?}: {refusal}"
            );
        }
    }

    #[test]
    fn run_label_names_a_drain_cap_only_when_set() {
        assert_eq!(DEFAULT_LEVERS.drain_cap_label(), "");
        let levers = Levers {
            drain_cap: Some(parse_drain_cap("16").unwrap()),
            ..DEFAULT_LEVERS
        };
        assert_eq!(levers.drain_cap_label(), " | drain cap 16 MiB");
    }

    #[test]
    fn in_hand_cap_accepts_positive_mib_as_whole_bytes() {
        for (value, bytes) in [
            ("16", 16 << 20),
            ("64", 64 << 20),
            ("128", 128 << 20),
            (" 0.5 ", 512 << 10),
            ("2.25", (2 << 20) + (256 << 10)),
        ] {
            let cap = parse_in_hand_cap(value).unwrap();
            assert_eq!(cap.bytes.get(), bytes, "{value}");
        }
        assert_eq!(parse_in_hand_cap("64").unwrap().mib, 64.0);
    }

    #[test]
    fn in_hand_cap_refuses_zero_negative_non_numbers_and_overflow_by_name() {
        for (value, why) in REFUSED {
            let refusal = parse_in_hand_cap(value).unwrap_err();
            assert!(
                refusal.contains(IN_HAND_CAP_ENV) && refusal.contains(why),
                "{value:?}: {refusal}"
            );
        }
    }

    // P37: the shipped levers, which the bake-gap replay runs at, lift the
    // drain budget and keep production's step order.
    #[test]
    fn the_default_levers_lift_the_drain_budget() {
        assert!(DEFAULT_LEVERS.drain_budget.is_none());
        assert!(DEFAULT_LEVERS.step_order.is_none());
    }

    // P37 (AC 22): the completed-reads walk pins the fixed-cost clock by
    // default and the real-time walk, which races disk reads, runs lifted;
    // the levers override either, and `lifted` lifts the pinned clock.
    #[test]
    fn the_completed_reads_walk_pins_its_clock_and_the_real_time_walk_is_exempt() {
        let resolve = |reads, mode, units, budget| resolve_drain_budget(reads, mode, units, budget);
        assert_eq!(
            resolve(ReadsMode::CompletedReads, None, None, None).unwrap(),
            Some(PINNED_DRAIN_BUDGET)
        );
        assert_eq!(
            resolve(ReadsMode::RealTime, None, None, None).unwrap(),
            None
        );
        assert_eq!(
            resolve(ReadsMode::CompletedReads, Some("lifted"), None, None).unwrap(),
            None
        );
        assert_eq!(
            resolve(ReadsMode::RealTime, Some(" pinned "), None, None).unwrap(),
            Some(PINNED_DRAIN_BUDGET)
        );
        // Over the pinned clock each lever replaces its own half.
        let priced = resolve(ReadsMode::CompletedReads, None, Some("1,2,3,4,5,6"), None)
            .unwrap()
            .unwrap();
        assert_eq!(priced.unit_ns, [1, 2, 3, 4, 5, 6]);
        assert_eq!(priced.budget_us, PINNED_DRAIN_BUDGET.budget_us);
        let timed = resolve(ReadsMode::CompletedReads, None, None, Some("20"))
            .unwrap()
            .unwrap();
        assert_eq!(timed.unit_ns, PINNED_DRAIN_BUDGET.unit_ns);
        assert_eq!(timed.budget_us, 20.0);
        // Over a lifted budget the two go together, as before the pin.
        assert!(resolve(ReadsMode::RealTime, None, Some("1,2,3,4,5,6"), None).is_err());
        assert_eq!(
            resolve(ReadsMode::RealTime, None, Some("1,2,3,4,5,6"), Some("20"))
                .unwrap()
                .map(|budget| budget.budget_us),
            Some(20.0)
        );
        for refused in [
            resolve(
                ReadsMode::CompletedReads,
                Some("lifted"),
                Some("1,2,3,4,5,6"),
                None,
            ),
            resolve(ReadsMode::CompletedReads, Some("off"), None, None),
            resolve(ReadsMode::CompletedReads, None, None, Some("0")),
        ] {
            assert!(refused.is_err(), "{refused:?}");
        }
        // The pinned clock prices every step and leaves the ceilings to
        // production.
        let limits = PINNED_DRAIN_BUDGET.limits();
        assert!(
            matches!(limits.clock, BudgetClock::UnitPriced(prices) if prices.iter().all(|&ns| ns > 0))
        );
        assert_eq!(limits.ceilings, LightmapBudgetStep::CEILINGS);
        assert!(
            limits.time.as_nanos().abs_diff(9_200) <= 1,
            "{:?}",
            limits.time
        );
    }

    #[test]
    fn step_order_and_priced_clock_parse_and_label_only_when_set() {
        assert_eq!(DEFAULT_LEVERS.drain_budget_label(), "");
        assert_eq!(
            parse_step_order("room-first").unwrap(),
            StepOrder::RoomFirst
        );
        assert_eq!(
            parse_step_order(" pairs-first ").unwrap(),
            StepOrder::PairsFirst
        );
        assert!(
            parse_step_order("first")
                .unwrap_err()
                .contains(STEP_ORDER_ENV)
        );
        let budget = parse_drain_budget("1,2,3,4,5,6", "280").unwrap();
        assert_eq!(budget.unit_ns, [1, 2, 3, 4, 5, 6]);
        assert_eq!(budget.limits().time, std::time::Duration::from_micros(280));
        assert!(parse_drain_budget("1,2,3", "280").is_err());
        assert!(parse_drain_budget("1,2,3,4,5,6", "0").is_err());
        let levers = Levers {
            step_order: Some(StepOrder::RoomFirst),
            drain_budget: Some(budget),
            ..DEFAULT_LEVERS
        };
        assert_eq!(
            levers.drain_budget_label(),
            " | order room-first | priced 280 us at 1,2,3,4,5,6 ns"
        );
    }

    #[test]
    fn run_label_names_an_in_hand_cap_only_when_set() {
        assert_eq!(DEFAULT_LEVERS.in_hand_cap_label(), "");
        let levers = Levers {
            in_hand_cap: Some(parse_in_hand_cap("16").unwrap()),
            ..DEFAULT_LEVERS
        };
        assert_eq!(levers.in_hand_cap_label(), " | in-hand cap 16 MiB");
    }
}
