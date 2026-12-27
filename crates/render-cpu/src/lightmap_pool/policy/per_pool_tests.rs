// Every policy suite, run once per pool under one model.
//
// A suite names `POOL`, the pool under test, and drives blocks of one plane
// each, plane A and plane B in turn. The pool under test holds what a suite
// asks of it; the other pool has a layer per block, so it never needs a repack
// or a growth. Every pair still installs and leaves through both pools, and the
// mirror still checks both.

macro_rules! pool_suites {
    ($($suite:ident: $kind:expr;)*) => {$(
        mod $suite {
            use super::super::*;

            const POOL: PoolKind = $kind;

            mod pool_test_fixtures {
                include!("pool_test_fixtures.rs");
            }
            mod batch_tests {
                include!("batch_tests.rs");
            }
            mod budget_tests {
                include!("budget_tests.rs");
            }
            mod budget_pin_tests {
                include!("budget_pin_tests.rs");
            }
            mod capped_pool_fixtures {
                include!("capped_pool_fixtures.rs");
            }
            mod compaction_proptests {
                include!("compaction_proptests.rs");
            }
            mod compaction_scale_tests {
                include!("compaction_scale_tests.rs");
            }
            mod compaction_tests {
                include!("compaction_tests.rs");
            }
            mod copy_order_equivalence_tests {
                include!("copy_order_equivalence_tests.rs");
            }
            mod growth_spread_tests {
                include!("growth_spread_tests.rs");
            }
            mod occupancy_tests {
                include!("occupancy_tests.rs");
            }
            mod hold_tests {
                include!("hold_tests.rs");
            }
            mod leftover_tests {
                include!("leftover_tests.rs");
            }
            mod no_lead_band_tests {
                include!("no_lead_band_tests.rs");
            }
            mod parked_test_fixtures {
                include!("parked_test_fixtures.rs");
            }
            mod parked_tests {
                include!("parked_tests.rs");
            }
            mod proptests {
                include!("proptests.rs");
            }
            mod reopen_latch_tests {
                include!("reopen_latch_tests.rs");
            }
            mod room_hold_tests {
                include!("room_hold_tests.rs");
            }
            mod reservation_tests {
                include!("reservation_tests.rs");
            }
            mod reset_spread_fixtures {
                include!("reset_spread_fixtures.rs");
            }
            mod reset_spread_tests {
                include!("reset_spread_tests.rs");
            }
            mod spread_tests {
                include!("spread_tests.rs");
            }
            mod sizing_tests {
                include!("sizing_tests.rs");
            }
            mod tests {
                include!("tests.rs");
            }
            mod victim_tests {
                include!("victim_tests.rs");
            }
            mod worker_cancel_tests {
                include!("worker_cancel_tests.rs");
            }
            mod worker_chain_equivalence_tests {
                include!("worker_chain_equivalence_tests.rs");
            }
            mod worker_plan_tests {
                include!("worker_plan_tests.rs");
            }
            mod whole_demand_tests {
                include!("whole_demand_tests.rs");
            }
        }
    )*};
}

pool_suites! {
    lightmap_pool: PoolKind::Lightmap;
    mask_pool: PoolKind::Mask;
}
