//! Tests for the walk levers: parsing and refusals, run labels, and the
//! drain budget each read mode resolves to.
//! See: context/lib/rendering_pipeline.md §4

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
fn leads_list_takes_metres_and_refuses_the_rest_by_name() {
    assert_eq!(parse_leads("0, 16,32.5"), Ok(vec![0.0, 16.0, 32.5]));
    for list in ["", "-1", "16,nan", "far"] {
        let why = parse_leads(list).unwrap_err();
        assert!(why.contains(LEADS_ENV), "{why}");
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
fn slice_count_accepts_a_positive_whole_count() {
    for (value, count) in [("256", 256), (" 224 ", 224), ("1", 1), ("1152", 1152)] {
        assert_eq!(
            parse_slice_count(value).unwrap().count.get(),
            count,
            "{value}"
        );
    }
}

#[test]
fn slice_count_refuses_zero_negative_non_numbers_and_overflow_by_name() {
    for (value, why) in [
        ("0", "zero count"),
        ("-0", "not a positive whole number"),
        ("-4", "not a positive whole number"),
        ("", "not a positive whole number"),
        ("many", "not a positive whole number"),
        ("256.5", "not a positive whole number"),
        ("1e3", "not a positive whole number"),
        ("99999999999999999999999", "too large"),
    ] {
        let refusal = parse_slice_count(value).unwrap_err();
        assert!(
            refusal.contains(SLICE_COUNT_ENV) && refusal.contains(why),
            "{value:?}: {refusal}"
        );
    }
}

#[test]
fn run_label_names_a_slice_count_only_when_set() {
    assert_eq!(DEFAULT_LEVERS.slice_count_label(), "");
    assert!(DEFAULT_LEVERS.slice_count.is_none());
    let levers = Levers {
        slice_count: Some(parse_slice_count("224").unwrap()),
        ..DEFAULT_LEVERS
    };
    assert_eq!(levers.slice_count_label(), " | slice count 224");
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

// The owner's walk ruling (2026-12-20): `measure` prices each unit at the
// slower target's measured cost under the renderer's real time budget;
// coverage keeps the tight pinned clock. The unit and budget levers replace
// their half of either.
#[test]
fn measurement_mode_prices_the_slower_target_at_the_real_budget() {
    let resolve = |mode, units, budget| {
        resolve_drain_budget(ReadsMode::CompletedReads, Some(mode), units, budget).unwrap()
    };
    assert_eq!(resolve("measure", None, None), Some(MEASURE_DRAIN_BUDGET));
    assert_eq!(MEASURE_DRAIN_BUDGET.unit_ns, PINNED_DRAIN_BUDGET.unit_ns);
    assert_eq!(
        MEASURE_DRAIN_BUDGET.limits().time,
        LIGHTMAP_DRAIN_TIME_BUDGET
    );
    let priced = resolve(" measure ", Some("1,2,3,4,5,6"), None).unwrap();
    assert_eq!(priced.unit_ns, [1, 2, 3, 4, 5, 6]);
    assert_eq!(priced.budget_us, MEASURE_DRAIN_BUDGET.budget_us);
    assert_eq!(
        resolve_drain_budget(ReadsMode::CompletedReads, None, None, None).unwrap(),
        Some(PINNED_DRAIN_BUDGET),
        "coverage stays the default"
    );
    let refusal =
        resolve_drain_budget(ReadsMode::CompletedReads, Some("measured"), None, None).unwrap_err();
    assert!(refusal.contains(DRAIN_BUDGET_ENV), "{refusal}");
}

#[test]
fn price_scale_accepts_a_positive_factor_and_refuses_the_rest_by_name() {
    for (value, factor) in [("1", 1.0), (" 0.9 ", 0.9), ("1.05", 1.05), ("2", 2.0)] {
        assert_eq!(parse_price_scale(value).unwrap().factor, factor, "{value}");
    }
    for value in ["0", "-1", "", "many", "inf", "NaN"] {
        let refusal = parse_price_scale(value).unwrap_err();
        assert!(refusal.contains(PRICE_SCALE_ENV), "{value:?}: {refusal}");
    }
}

// The scale multiplies every price the walk charges, each budget unit's and
// each applied target unit's, and leaves the budget's time; the label names
// it only when set.
#[test]
fn price_scale_scales_every_price_and_labels_only_when_set() {
    let measure = Levers {
        drain_budget: Some(MEASURE_DRAIN_BUDGET),
        ..DEFAULT_LEVERS
    };
    assert_eq!(measure.target_unit_ns(), WALK_NS_PER_TARGET_UNIT);
    assert!(!measure.drain_budget_label().contains("scale"));
    let scaled = Levers {
        price_scale: Some(parse_price_scale("1.1").unwrap()),
        ..measure
    };
    let limits = scaled.drain_limits().unwrap();
    assert_eq!(limits.time, LIGHTMAP_DRAIN_TIME_BUDGET);
    let BudgetClock::UnitPriced(prices) = limits.clock else {
        panic!("a priced clock");
    };
    for (price, base) in prices.iter().zip(MEASURE_DRAIN_BUDGET.unit_ns) {
        assert_eq!(*price, (base as f64 * 1.1).round() as u64);
    }
    assert_eq!(
        scaled.target_unit_ns(),
        (WALK_NS_PER_TARGET_UNIT as f64 * 1.1).round() as u64
    );
    assert!(scaled.drain_budget_label().ends_with(" | price scale 1.1"));
    let lifted = Levers {
        price_scale: scaled.price_scale,
        ..DEFAULT_LEVERS
    };
    assert!(
        lifted.drain_limits().is_none(),
        "a lifted budget stays lifted"
    );
    assert_eq!(lifted.target_unit_ns(), scaled.target_unit_ns());
}
