// One memory snapshot: ledger rows by family and lifetime, derived and host rows,
// independent totals and `unattributed`, every number with its source and scope.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use serde::{Deserialize, Serialize};

use crate::host::HostReading;
use crate::ledger::{FamilyRow, LedgerSummary, UnclaimedRow};
use crate::peaks::LedgerPeaks;
use crate::pool::Pool;
use crate::row::Family;
use crate::total::{Amount, Scope, Source, Total, signed};

/// The gaps outside the creation chokepoint that every snapshot names, each
/// as ledger rows, a derived row, or in `unattributed`'s description.
pub const NAMED_GAPS: [&str; 6] = [
    "query_sets",
    "swapchain",
    "glyphon",
    "egui_wgpu",
    "wgpu_staging",
    "driver_padding",
];

/// What everything uses, at one moment. Built on demand, never per frame:
/// readers (capture, the live section, the dev panel, playback) all render
/// this one shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySnapshot {
    /// Wall-clock time the snapshot was built, Unix epoch milliseconds: what
    /// a reducer pairs with outside samples.
    pub unix_ms: u64,
    pub ledger_epoch: u64,
    /// Ledger rows summed by family and lifetime, family then lifetime order.
    pub families: Vec<FamilyRow>,
    /// The `unclaimed` family's rows one by one, by label.
    pub unclaimed: Vec<UnclaimedRow>,
    /// Requested bytes of every ledger row, pending-free included. Never
    /// driver memory.
    pub ledger_total: Total,
    pub pending_free_bytes: u64,
    /// The ledger total and each family at their highest since the last
    /// playback window closed. Only that window's snapshot takes them.
    pub peaks: LedgerPeaks,
    pub swapchain: SwapchainRow,
    pub host_rows: Vec<HostReading>,
    /// Streaming pools by physical capacity, live, mandatory, high-water and
    /// free room, each with its retiring generation apart.
    pub pools: Vec<Pool>,
    /// Totals from outside the ledger, each available or not with a reason.
    pub independent_totals: Vec<Total>,
    pub unattributed: Unattributed,
    pub named_gaps: Vec<NamedGap>,
}

/// The swapchain's derived row: its configured extent and format times an
/// image count the renderer states as assumed, or absent with the reason.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum SwapchainRow {
    Derived {
        width: u32,
        height: u32,
        format: String,
        image_count: u32,
        /// The driver chooses the real count; this one is the configured
        /// frame latency plus the image on screen.
        image_count_assumed: bool,
        bytes: u64,
    },
    Absent {
        reason: String,
    },
}

impl SwapchainRow {
    /// A row derived from a configured surface: `width × height ×
    /// bytes_per_texel × image_count`, the count stated as assumed.
    pub fn derived(
        width: u32,
        height: u32,
        format: impl Into<String>,
        bytes_per_texel: u64,
        image_count: u32,
    ) -> SwapchainRow {
        SwapchainRow::Derived {
            width,
            height,
            format: format.into(),
            image_count,
            image_count_assumed: true,
            bytes: u64::from(width) * u64::from(height) * bytes_per_texel * u64::from(image_count),
        }
    }

    pub fn absent(reason: impl Into<String>) -> SwapchainRow {
        SwapchainRow::Absent {
            reason: reason.into(),
        }
    }

    /// The derived bytes, or `None` when absent. Absence never reads as 0.
    pub fn bytes(&self) -> Option<u64> {
        match self {
            SwapchainRow::Derived { bytes, .. } => Some(*bytes),
            SwapchainRow::Absent { .. } => None,
        }
    }
}

/// `unattributed`: an independent total less the ledger total, signed and
/// never clamped, or unavailable with its reason. `covers` names what it
/// holds that no row counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unattributed {
    pub total: Total,
    pub covers: Vec<String>,
}

/// One gap outside the creation chokepoint and how the snapshot accounts
/// for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedGap {
    pub name: String,
    pub treatment: GapTreatment,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "treatment")]
pub enum GapTreatment {
    /// Created through the chokepoint after all: rows under `family`.
    LedgerRows { family: Family },
    /// A row derived beside the ledger, not one of its rows.
    DerivedRow { bytes: u64 },
    /// Not computable here; its bytes land in `unattributed`.
    InUnattributed { why: String },
    /// Not present in this run, with the reason.
    Absent { reason: String },
}

impl NamedGap {
    pub fn new(name: &str, treatment: GapTreatment) -> NamedGap {
        NamedGap {
            name: name.to_owned(),
            treatment,
        }
    }
}

/// What a snapshot holds beside the ledger's own rows.
#[derive(Clone, Debug)]
pub struct SnapshotParts {
    pub unix_ms: u64,
    /// The ledger total's scope: the device, its backend, the build profile.
    pub device_scope: Scope,
    pub swapchain: SwapchainRow,
    pub host_rows: Vec<HostReading>,
    pub pools: Vec<Pool>,
    pub independent_totals: Vec<Total>,
    pub named_gaps: Vec<NamedGap>,
}

impl MemorySnapshot {
    pub fn build(summary: LedgerSummary, parts: SnapshotParts) -> MemorySnapshot {
        let ledger_bytes = summary.bytes();
        let covers = parts
            .named_gaps
            .iter()
            .filter(|gap| matches!(gap.treatment, GapTreatment::InUnattributed { .. }))
            .map(|gap| gap.name.clone())
            .collect();
        MemorySnapshot {
            unix_ms: parts.unix_ms,
            ledger_epoch: summary.epoch,
            pending_free_bytes: summary.pending_free_bytes(),
            ledger_total: Total::bytes(
                Source::Ledger,
                parts.device_scope.clone(),
                signed(ledger_bytes),
            ),
            families: summary.families,
            unclaimed: summary.unclaimed,
            peaks: summary.peaks,
            swapchain: parts.swapchain,
            host_rows: parts.host_rows,
            pools: parts.pools,
            unattributed: Unattributed {
                total: unattributed(ledger_bytes, &parts.independent_totals, &parts.device_scope),
                covers,
            },
            independent_totals: parts.independent_totals,
            named_gaps: parts.named_gaps,
        }
    }

    /// Bytes held under `family`, every lifetime.
    pub fn family_bytes(&self, family: Family) -> u64 {
        self.families
            .iter()
            .filter(|row| row.family == family)
            .map(FamilyRow::bytes)
            .sum()
    }

    /// Every total the snapshot carries: the ledger's, the independent ones
    /// and `unattributed`.
    pub fn totals(&self) -> impl Iterator<Item = &Total> {
        std::iter::once(&self.ledger_total)
            .chain(&self.independent_totals)
            .chain(std::iter::once(&self.unattributed.total))
    }
}

/// Whether `source` counts allocations, comparable with the ledger's
/// requested bytes: the allocator's allocated total or the Metal device's.
/// Reserved bytes include free room in blocks and never feed `unattributed`.
fn feeds_unattributed(source: &Source) -> bool {
    matches!(source, Source::AllocatorAllocated | Source::MetalDevice)
}

/// The first allocation-counting independent total with bytes, less the
/// ledger total, signed. With none, unavailable, naming why each one is.
pub fn unattributed(ledger_bytes: u64, independent: &[Total], device_scope: &Scope) -> Total {
    let candidates = independent
        .iter()
        .filter(|total| feeds_unattributed(&total.source));
    let mut reasons = Vec::new();
    for total in candidates {
        match &total.amount {
            Amount::Bytes(bytes) => {
                return Total::bytes(
                    Source::Unattributed {
                        independent: Some(Box::new(total.source.clone())),
                    },
                    total.scope.clone(),
                    bytes.saturating_sub(signed(ledger_bytes)),
                );
            }
            Amount::Unavailable { reason } => {
                reasons.push(format!("{}: {reason}", source_name(&total.source)));
            }
        }
    }
    let reason = if reasons.is_empty() {
        format!("no independent device total on {}", device_scope.platform)
    } else {
        format!("no independent device total ({})", reasons.join("; "))
    };
    Total::unavailable(
        Source::Unattributed { independent: None },
        device_scope.clone(),
        reason,
    )
}

fn source_name(source: &Source) -> &'static str {
    match source {
        Source::Ledger => "ledger",
        Source::AllocatorAllocated => "allocator report (allocated)",
        Source::AllocatorReserved => "allocator report (reserved)",
        Source::MetalDevice => "Metal device currentAllocatedSize",
        Source::OsProcess { .. } => "OS process sample",
        Source::Unattributed { .. } => "unattributed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::Ledger;
    use crate::row::{Allocation, Lifetime, ResourceKind};
    use crate::total::{BuildProfile, Extent};
    use std::sync::Arc;

    fn scope(platform: &str) -> Scope {
        Scope {
            extent: Extent::Device,
            platform: platform.into(),
            build_profile: BuildProfile::current(),
        }
    }

    fn parts(independent_totals: Vec<Total>) -> SnapshotParts {
        SnapshotParts {
            unix_ms: 1,
            device_scope: scope("dx12"),
            swapchain: SwapchainRow::absent("offscreen"),
            host_rows: Vec::new(),
            pools: Vec::new(),
            independent_totals,
            named_gaps: vec![
                NamedGap::new(
                    "query_sets",
                    GapTreatment::LedgerRows {
                        family: Family::QuerySets,
                    },
                ),
                NamedGap::new(
                    "glyphon",
                    GapTreatment::InUnattributed {
                        why: "inside its own crate".into(),
                    },
                ),
            ],
        }
    }

    fn ledger_with(bytes: u64) -> LedgerSummary {
        let ledger = Arc::new(Ledger::new());
        let entry = ledger.record(Allocation {
            kind: ResourceKind::Buffer,
            bytes,
            bytes_assumed: false,
            label: Some("row"),
        });
        let summary = ledger.summary();
        drop(entry);
        summary
    }

    #[test]
    fn unattributed_is_signed_difference() {
        for (independent, expected) in [(1_500, 500), (600, -400), (1_000, 0)] {
            let snapshot = MemorySnapshot::build(
                ledger_with(1_000),
                parts(vec![Total::bytes(
                    Source::AllocatorAllocated,
                    scope("dx12"),
                    independent,
                )]),
            );
            assert_eq!(snapshot.unattributed.total.bytes_value(), Some(expected));
            assert_eq!(
                snapshot.ledger_total.bytes_value().unwrap()
                    + snapshot.unattributed.total.bytes_value().unwrap(),
                independent,
                "ledger plus unattributed is the independent total"
            );
            assert_eq!(
                snapshot.unattributed.total.source,
                Source::Unattributed {
                    independent: Some(Box::new(Source::AllocatorAllocated)),
                }
            );
        }
    }

    #[test]
    fn unattributed_unavailable_without_independent_total() {
        let none = MemorySnapshot::build(ledger_with(64), parts(Vec::new()));
        match &none.unattributed.total.amount {
            Amount::Unavailable { reason } => assert!(reason.contains("dx12"), "{reason}"),
            amount => panic!("expected unavailable, got {amount:?}"),
        }
        assert_eq!(none.unattributed.total.bytes_value(), None);

        // An unavailable total names its reason through; a reserved total
        // never stands in for an allocated one.
        let unavailable = MemorySnapshot::build(
            ledger_with(64),
            parts(vec![
                Total::bytes(Source::AllocatorReserved, scope("metal"), 4096),
                Total::unavailable(
                    Source::MetalDevice,
                    scope("metal"),
                    "needs the dev-tools feature",
                ),
            ]),
        );
        match &unavailable.unattributed.total.amount {
            Amount::Unavailable { reason } => {
                assert!(reason.contains("dev-tools"), "{reason}")
            }
            amount => panic!("expected unavailable, got {amount:?}"),
        }
    }

    #[test]
    fn every_total_names_source_and_scope() {
        let snapshot = MemorySnapshot::build(
            ledger_with(10),
            parts(vec![
                Total::bytes(Source::AllocatorAllocated, scope("vulkan"), 20),
                Total::bytes(Source::AllocatorReserved, scope("vulkan"), 40),
            ]),
        );
        let json = serde_json::to_value(&snapshot).unwrap();
        let mut totals = vec![&json["ledger_total"], &json["unattributed"]["total"]];
        totals.extend(json["independent_totals"].as_array().unwrap());
        assert_eq!(totals.len(), 4);
        for total in totals {
            assert!(total["source"]["kind"].is_string(), "{total}");
            assert!(total["scope"]["extent"].is_string(), "{total}");
            assert!(total["scope"]["platform"].is_string(), "{total}");
            assert!(total["scope"]["build_profile"].is_string(), "{total}");
        }
        assert_eq!(snapshot.totals().count(), 4);
    }

    #[test]
    fn unattributed_names_every_gap_it_holds() {
        let snapshot = MemorySnapshot::build(ledger_with(10), parts(Vec::new()));
        assert_eq!(snapshot.unattributed.covers, vec!["glyphon".to_string()]);
    }

    #[test]
    fn swapchain_row_derives_bytes_and_states_the_image_count_assumed() {
        let row = SwapchainRow::derived(1920, 1080, "bgra8unorm-srgb", 4, 3);
        assert_eq!(row.bytes(), Some(1920 * 1080 * 4 * 3));
        assert!(matches!(
            row,
            SwapchainRow::Derived {
                image_count_assumed: true,
                ..
            }
        ));
        assert_eq!(SwapchainRow::absent("no surface").bytes(), None);
    }

    #[test]
    fn a_snapshot_round_trips_through_json() {
        let ledger = Arc::new(Ledger::new());
        let _entry = {
            let _claim = crate::scope(Family::Sh, Lifetime::LevelSet(3));
            ledger.record(Allocation {
                kind: ResourceKind::Texture,
                bytes: 128,
                bytes_assumed: false,
                label: Some("sh"),
            })
        };
        let snapshot = MemorySnapshot::build(ledger.summary(), parts(Vec::new()));
        let json = serde_json::to_string(&snapshot).unwrap();
        assert!(json.contains("\"level_set\":3"), "{json}");
        let back: MemorySnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back, snapshot);
    }
}
