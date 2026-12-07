// Performance tab memory block: one memory snapshot as totals, families, `unclaimed`, pools,
// host rows, the swapchain and the named gaps, read on demand and never per frame.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::time::{Duration, Instant};

use postretro_memory::{
    Amount, BuildProfile, Extent, Family, GapTreatment, HighWaterRead, HighWaterSince,
    MemorySnapshot, Pool, PoolId, PoolPart, PoolRoom, Scope, Source, SwapchainRow, Total,
};

use super::super::{MemoryReads, Renderer};

/// How often an open memory block reads the ledger again.
pub const MEMORY_REFRESH_INTERVAL: Duration = Duration::from_secs(1);

/// The memory block's state: the last snapshot it read, its rows, and when.
///
/// The panel draws every frame it is open, so a block reads at most once per
/// [`MEMORY_REFRESH_INTERVAL`], or at once when asked. A closed panel, another
/// tab or a collapsed block reads nothing. Every read peeks at the pools'
/// high-water, so the panel never moves a playback window's baseline.
#[derive(Debug, Default)]
pub struct MemoryPanel {
    snapshot: Option<MemorySnapshot>,
    sections: Vec<MemorySection>,
    /// The SH pools' rows for the Streaming tab, formatted once per read so
    /// an open tab draws them without re-formatting every frame.
    sh_pool_rows: Vec<(String, String)>,
    read_at: Option<Instant>,
    refresh_requested: bool,
}

impl MemoryPanel {
    /// The last snapshot read, if any.
    pub fn snapshot(&self) -> Option<&MemorySnapshot> {
        self.snapshot.as_ref()
    }

    /// The last snapshot's rows, as [`memory_sections`] renders them.
    pub fn sections(&self) -> &[MemorySection] {
        &self.sections
    }

    /// The last snapshot's SH pool rows, as the Streaming tab lists them.
    pub fn sh_pool_rows(&self) -> &[(String, String)] {
        &self.sh_pool_rows
    }

    /// Reads the next draw, whatever the interval.
    pub fn request_refresh(&mut self) {
        self.refresh_requested = true;
    }

    /// Reads a snapshot through `read` when one is due: the first read, past
    /// the interval, or when asked. `read` is always handed
    /// [`HighWaterRead::Peek`]. Returns whether it read.
    pub fn refresh_with(
        &mut self,
        now: Instant,
        read: impl FnOnce(HighWaterRead) -> MemorySnapshot,
    ) -> bool {
        let due = self.refresh_requested
            || self
                .read_at
                .is_none_or(|at| now.saturating_duration_since(at) >= MEMORY_REFRESH_INTERVAL);
        if !due {
            return false;
        }
        let snapshot = read(HighWaterRead::Peek);
        self.sections = memory_sections(&snapshot);
        self.sh_pool_rows = pool_rows(
            snapshot
                .pools
                .iter()
                .filter(|pool| pool.family == Family::Sh),
        );
        self.snapshot = Some(snapshot);
        self.read_at = Some(now);
        self.refresh_requested = false;
        true
    }
}

/// What a tab that shows memory receives: the block's state, and the SH
/// session's mandatory set, asked for only when a read is due.
pub struct MemoryFeed<'a> {
    pub panel: &'a mut MemoryPanel,
    pub sh_mandatory: &'a dyn Fn() -> Option<Vec<u32>>,
}

impl MemoryFeed<'_> {
    /// Refreshes the block from the renderer's ledger when due.
    pub(super) fn refresh(&mut self, renderer: &Renderer) {
        let sh_mandatory = self.sh_mandatory;
        self.panel.refresh_with(Instant::now(), |high_water| {
            let mandatory = sh_mandatory();
            renderer.memory_snapshot_with(MemoryReads {
                sh_mandatory_clusters: mandatory.as_deref(),
                high_water,
            })
        });
    }
}

/// One titled group of label and value rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemorySection {
    pub title: &'static str,
    pub rows: Vec<(String, String)>,
}

/// The dev panel's data model: one snapshot as rows. Every figure is read
/// from the snapshot as it stands; no total is summed or differenced here.
/// The capture block, the live section and playback carry the same snapshot
/// in its serde form.
pub fn memory_sections(snapshot: &MemorySnapshot) -> Vec<MemorySection> {
    vec![
        MemorySection {
            title: "Totals",
            rows: totals_rows(snapshot),
        },
        MemorySection {
            title: "Families",
            rows: snapshot
                .families
                .iter()
                .map(|row| {
                    let mut value = format!(
                        "{} live, {} pending-free, {} rows",
                        bytes(row.live_bytes),
                        bytes(row.pending_free_bytes),
                        row.rows
                    );
                    if row.assumed_bytes > 0 {
                        value.push_str(&format!(", {} assumed", bytes(row.assumed_bytes)));
                    }
                    (format!("{} · {}", row.family, row.lifetime), value)
                })
                .collect(),
        },
        MemorySection {
            title: "Ledger peaks",
            rows: [
                (
                    "counted since".to_owned(),
                    since_label(snapshot.peaks.since, "the device was made"),
                ),
                ("ledger total".to_owned(), bytes(snapshot.peaks.total_bytes)),
            ]
            .into_iter()
            .chain(
                snapshot
                    .peaks
                    .families
                    .iter()
                    .map(|peak| (peak.family.to_string(), bytes(peak.bytes))),
            )
            .collect(),
        },
        MemorySection {
            title: "Unclaimed",
            rows: snapshot
                .unclaimed
                .iter()
                .map(|row| {
                    (
                        format!("{} ({}, {})", row.label, row.kind.name(), row.lifetime),
                        format!("{} {}", bytes(row.bytes), row_state(row.state)),
                    )
                })
                .collect(),
        },
        MemorySection {
            title: "Pools",
            rows: pool_rows(&snapshot.pools),
        },
        MemorySection {
            title: "Host",
            rows: snapshot
                .host_rows
                .iter()
                .map(|reading| {
                    (
                        format!("{} · {}", reading.owner, reading.name),
                        format!("{} reserved", bytes(reading.reserved_bytes)),
                    )
                })
                .collect(),
        },
        MemorySection {
            title: "Swapchain",
            rows: vec![swapchain_row(&snapshot.swapchain)],
        },
        MemorySection {
            title: "Named gaps",
            rows: snapshot
                .named_gaps
                .iter()
                .map(|gap| (gap.name.clone(), gap_treatment(&gap.treatment)))
                .collect(),
        },
    ]
}

fn totals_rows(snapshot: &MemorySnapshot) -> Vec<(String, String)> {
    let mut rows = vec![total_row(&snapshot.ledger_total)];
    rows.extend(snapshot.independent_totals.iter().map(total_row));
    rows.push(total_row(&snapshot.unattributed.total));
    rows.push((
        "unattributed covers".to_owned(),
        if snapshot.unattributed.covers.is_empty() {
            "no named gap".to_owned()
        } else {
            snapshot.unattributed.covers.join(", ")
        },
    ));
    rows.push((
        "pending-free (in the ledger total)".to_owned(),
        bytes(snapshot.pending_free_bytes),
    ));
    rows.push(("ledger epoch".to_owned(), snapshot.ledger_epoch.to_string()));
    rows
}

fn total_row(total: &Total) -> (String, String) {
    let signed = matches!(total.source, Source::Unattributed { .. });
    (
        format!(
            "{} · {}",
            source_label(&total.source),
            scope_label(&total.scope)
        ),
        amount(&total.amount, signed),
    )
}

/// Every streaming pool's rows, physical bytes throughout: one line per
/// part, then the pool's retiring bytes and footprint peak.
pub(super) fn pool_rows<'a>(pools: impl IntoIterator<Item = &'a Pool>) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for pool in pools {
        let name = pool_name(pool.pool);
        for row in &pool.rows {
            let mut value = format!(
                "live {} · high-water {} · capacity {} · mandatory {}",
                bytes(row.live_bytes),
                bytes(row.high_water_bytes),
                bytes(row.capacity_bytes),
                amount(&row.mandatory, false),
            );
            if row.reserved_bytes > 0 {
                value.push_str(&format!(" · reserved {}", bytes(row.reserved_bytes)));
            }
            value.push_str(" · ");
            value.push_str(&room(&row.room));
            rows.push((format!("{name} {}", part_name(row.part)), value));
        }
        rows.push((format!("{name} retiring"), bytes(pool.retiring_bytes)));
        rows.push((
            format!("{name} footprint high-water"),
            bytes(pool.footprint_high_water_bytes),
        ));
        rows.push((
            format!("{name} high-water since"),
            since_label(pool.high_water_since, "the level loaded"),
        ));
    }
    rows
}

/// What a peak counts from; `created` names the creation for this kind of
/// peak (the level's load for a pool, the device for the ledger).
fn since_label(since: HighWaterSince, created: &str) -> String {
    match since {
        HighWaterSince::Created => format!("{created} (no playback memory window has taken it)"),
        HighWaterSince::WindowTake { takes } => {
            format!("playback memory window take {takes}")
        }
    }
}

fn room(room: &PoolRoom) -> String {
    match room {
        PoolRoom::Runs(runs) => format!(
            "free {} in {} runs, largest {}, tail {}",
            bytes(runs.total_bytes),
            runs.count,
            bytes(runs.largest_bytes),
            bytes(runs.tail_bytes),
        ),
        PoolRoom::Layers(layers) => format!(
            "{} of {} layers free whole ({}), band headroom {}, held {}",
            layers.free_whole_layers,
            layers.layers,
            bytes(layers.free_whole_layer_bytes),
            bytes(layers.band_headroom_bytes),
            bytes(layers.held_room_bytes),
        ),
        PoolRoom::Spare => "spare layer, never free".to_owned(),
        PoolRoom::Unlisted { free_bytes } => format!("free {}", bytes(*free_bytes)),
    }
}

fn pool_name(pool: PoolId) -> String {
    match pool {
        PoolId::ShDense => "sh dense".to_owned(),
        PoolId::ShSparse { section } => format!("sh sparse (id {section})"),
        PoolId::ShMoverTables => "sh mover tables".to_owned(),
        PoolId::Lightmap => "lightmap".to_owned(),
        PoolId::LightmapMask => "lightmap mask".to_owned(),
    }
}

const fn part_name(part: PoolPart) -> &'static str {
    match part {
        PoolPart::Slots => "slots",
        PoolPart::Entries => "entries",
        PoolPart::Tiles => "tiles",
        PoolPart::Tables => "tables",
        PoolPart::Layers => "layers",
        PoolPart::Spare => "spare",
    }
}

fn swapchain_row(swapchain: &SwapchainRow) -> (String, String) {
    match swapchain {
        SwapchainRow::Derived {
            width,
            height,
            format,
            image_count,
            image_count_assumed,
            bytes: total,
        } => (
            format!("swapchain {width}×{height} {format}"),
            format!(
                "{} ({image_count} images{})",
                bytes(*total),
                if *image_count_assumed {
                    ", count assumed"
                } else {
                    ""
                }
            ),
        ),
        SwapchainRow::Absent { reason } => ("swapchain".to_owned(), format!("absent: {reason}")),
    }
}

fn gap_treatment(treatment: &GapTreatment) -> String {
    match treatment {
        GapTreatment::LedgerRows { family } => format!("ledger rows under {family}"),
        GapTreatment::DerivedRow { bytes: total } => format!("derived row, {}", bytes(*total)),
        GapTreatment::InUnattributed { why } => format!("in unattributed: {why}"),
        GapTreatment::Absent { reason } => format!("absent: {reason}"),
    }
}

fn source_label(source: &Source) -> String {
    match source {
        Source::Ledger => "ledger (requested bytes)".to_owned(),
        Source::AllocatorAllocated => "allocator report, allocated".to_owned(),
        Source::AllocatorReserved => "allocator report, reserved".to_owned(),
        Source::MetalDevice => "Metal device currentAllocatedSize".to_owned(),
        Source::OsProcess { measure } => format!("OS process sample ({measure})"),
        Source::Unattributed {
            independent: Some(independent),
        } => format!("unattributed (vs {})", source_label(independent)),
        Source::Unattributed { independent: None } => "unattributed".to_owned(),
    }
}

fn scope_label(scope: &Scope) -> String {
    let extent = match scope.extent {
        Extent::Process => "process",
        Extent::Device => "device",
        Extent::SystemWide => "system-wide",
    };
    let profile = match scope.build_profile {
        BuildProfile::DebugAssertions => "debug assertions",
        BuildProfile::NoDebugAssertions => "no debug assertions",
    };
    format!("{extent}, {}, {profile}", scope.platform)
}

/// A total's value; absent is its reason, never zero. `signed` marks a
/// difference, whose sign is always shown.
fn amount(amount: &Amount, signed: bool) -> String {
    match amount {
        Amount::Bytes(value) if *value < 0 => format!("-{}", bytes(value.unsigned_abs())),
        Amount::Bytes(value) if signed => format!("+{}", bytes(value.unsigned_abs())),
        Amount::Bytes(value) => bytes(value.unsigned_abs()),
        Amount::Unavailable { reason } => format!("unavailable: {reason}"),
    }
}

fn row_state(state: postretro_memory::RowState) -> &'static str {
    match state {
        postretro_memory::RowState::Live => "live",
        postretro_memory::RowState::PendingFree => "pending-free",
    }
}

/// Binary units with two decimals above bytes, the exact count beside them.
fn bytes(value: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if value < 1024 {
        return format!("{value} B");
    }
    let mut scaled = value as f64 / 1024.0;
    let mut unit = UNITS[0];
    for next in &UNITS[1..] {
        if scaled < 1024.0 {
            break;
        }
        scaled /= 1024.0;
        unit = next;
    }
    format!("{scaled:.2} {unit} ({value} B)")
}

/// The Performance tab's memory block: refreshes when due and draws the
/// last snapshot's rows.
pub(super) fn draw_memory_block(ui: &mut egui::Ui, renderer: &Renderer, mut feed: MemoryFeed<'_>) {
    egui::CollapsingHeader::new("Memory")
        .default_open(true)
        .show(ui, |ui| {
            if ui.button("Read now").clicked() {
                feed.panel.request_refresh();
            }
            feed.refresh(renderer);
            ui.label(
                egui::RichText::new(format!(
                    "Ledger snapshot, re-read every {} s while shown; pool high-water and \
                     ledger peaks peeked, never reset.",
                    MEMORY_REFRESH_INTERVAL.as_secs()
                ))
                .weak(),
            );
            for section in feed.panel.sections() {
                egui::CollapsingHeader::new(section.title)
                    .id_salt(("memory_block", section.title))
                    .default_open(section.title != "Named gaps")
                    .show(ui, |ui| {
                        draw_rows(ui, ("memory_block_grid", section.title), &section.rows)
                    });
            }
        });
}

/// Label and value rows in a two-column grid; "none" for an empty list.
pub(super) fn draw_rows(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    rows: &[(String, String)],
) {
    if rows.is_empty() {
        ui.label("none");
        return;
    }
    egui::Grid::new(id)
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            for (label, value) in rows {
                ui.label(label.as_str());
                ui.label(egui::RichText::new(value).monospace());
                ui.end_row();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_memory::{
        Allocation, Family, FreeRuns, HighWater, Ledger, Lifetime, NamedGap, PoolRow, ResourceKind,
        SnapshotParts,
    };
    use std::sync::Arc;

    fn scope() -> Scope {
        Scope {
            extent: Extent::Device,
            platform: "vulkan".into(),
            build_profile: BuildProfile::DebugAssertions,
        }
    }

    fn snapshot(independent: Vec<Total>, pool_high_water: u64) -> MemorySnapshot {
        let ledger = Arc::new(Ledger::new());
        let _unclaimed = ledger.record(Allocation {
            kind: ResourceKind::Buffer,
            bytes: 256,
            bytes_assumed: false,
            label: Some("forgotten buffer"),
        });
        let _sh = {
            let _claim = postretro_memory::scope(Family::Sh, Lifetime::LevelSet(2));
            ledger.record(Allocation {
                kind: ResourceKind::Texture,
                bytes: 3 << 20,
                bytes_assumed: false,
                label: Some("sh dense"),
            })
        };
        MemorySnapshot::build(
            ledger.summary(),
            SnapshotParts {
                unix_ms: 7,
                device_scope: scope(),
                swapchain: SwapchainRow::derived(64, 32, "Bgra8UnormSrgb", 4, 3),
                host_rows: vec![postretro_memory::HostReading {
                    owner: "test".into(),
                    name: "scratch".into(),
                    reserved_bytes: 4096,
                }],
                pools: vec![Pool {
                    pool: PoolId::ShDense,
                    family: Family::Sh,
                    rows: vec![PoolRow {
                        part: PoolPart::Slots,
                        capacity_bytes: 4096,
                        live_bytes: 1024,
                        reserved_bytes: 0,
                        mandatory: Amount::Unavailable {
                            reason: "no mandatory set".into(),
                        },
                        high_water_bytes: pool_high_water,
                        room: PoolRoom::Runs(FreeRuns::from_units(1024, [], 1, 4096)),
                    }],
                    retiring_bytes: 0,
                    footprint_high_water_bytes: 4096,
                    high_water_since: HighWaterSince::WindowTake { takes: 2 },
                }],
                independent_totals: independent,
                named_gaps: vec![NamedGap::new(
                    "glyphon",
                    GapTreatment::InUnattributed {
                        why: "own crate".into(),
                    },
                )],
            },
        )
    }

    fn row<'a>(sections: &'a [MemorySection], title: &str, label: &str) -> &'a str {
        sections
            .iter()
            .find(|section| section.title == title)
            .and_then(|section| section.rows.iter().find(|(row, _)| row == label))
            .map(|(_, value)| value.as_str())
            .unwrap_or_else(|| panic!("{title} / {label} in {sections:#?}"))
    }

    // The block shows every part of the snapshot as the snapshot states it:
    // a negative `unattributed` keeps its sign, an absent one its reason.
    #[test]
    fn memory_sections_show_every_part_of_the_snapshot() {
        let measured = snapshot(
            vec![Total::bytes(Source::AllocatorAllocated, scope(), 1024)],
            2048,
        );
        let sections = memory_sections(&measured);
        let titles: Vec<&str> = sections.iter().map(|section| section.title).collect();
        assert_eq!(
            titles,
            [
                "Totals",
                "Families",
                "Ledger peaks",
                "Unclaimed",
                "Pools",
                "Host",
                "Swapchain",
                "Named gaps"
            ]
        );
        let ledger_bytes = (3 << 20) + 256;
        assert_eq!(
            row(
                &sections,
                "Totals",
                "ledger (requested bytes) · device, vulkan, debug assertions"
            ),
            bytes(ledger_bytes)
        );
        assert_eq!(
            row(
                &sections,
                "Totals",
                "unattributed (vs allocator report, allocated) · device, vulkan, debug assertions"
            ),
            format!("-{}", bytes(ledger_bytes - 1024)),
            "a negative difference reads negative"
        );
        assert_eq!(row(&sections, "Totals", "unattributed covers"), "glyphon");
        assert_eq!(
            row(&sections, "Unclaimed", "forgotten buffer (buffer, device)"),
            "256 B live"
        );
        let peaks = "Ledger peaks";
        assert_eq!(
            row(&sections, peaks, "counted since"),
            "the device was made (no playback memory window has taken it)",
            "the panel peeks, so nothing took the test ledger's peaks"
        );
        assert_eq!(row(&sections, peaks, "ledger total"), bytes(ledger_bytes));
        assert_eq!(row(&sections, peaks, "sh"), bytes(3 << 20));
        assert_eq!(row(&sections, peaks, "unclaimed"), bytes(256));
        assert_eq!(
            row(&sections, "Families", "sh · level_set(2)"),
            "3.00 MiB (3145728 B) live, 0 B pending-free, 1 rows"
        );
        assert_eq!(
            row(&sections, "Pools", "sh dense slots"),
            "live 1.00 KiB (1024 B) · high-water 2.00 KiB (2048 B) · capacity 4.00 KiB \
             (4096 B) · mandatory unavailable: no mandatory set · free 3.00 KiB (3072 B) in 1 \
             runs, largest 3.00 KiB (3072 B), tail 3.00 KiB (3072 B)"
        );
        assert_eq!(
            row(&sections, "Pools", "sh dense high-water since"),
            "playback memory window take 2"
        );
        assert_eq!(
            row(&sections, "Host", "test · scratch"),
            "4.00 KiB (4096 B) reserved"
        );
        assert_eq!(
            row(&sections, "Swapchain", "swapchain 64×32 Bgra8UnormSrgb"),
            "24.00 KiB (24576 B) (3 images, count assumed)"
        );
        assert_eq!(
            row(&sections, "Named gaps", "glyphon"),
            "in unattributed: own crate"
        );

        let absent = memory_sections(&snapshot(Vec::new(), 2048));
        let unattributed = absent[0]
            .rows
            .iter()
            .find(|(label, _)| label.starts_with("unattributed ·"))
            .expect("unattributed has a row");
        assert!(
            unattributed.1.starts_with("unavailable: "),
            "absent is a reason, never zero: {unattributed:?}"
        );
    }

    // The block reads at most once per interval, at once when asked, and
    // hands its reader `Peek` every time.
    #[test]
    fn memory_panel_reads_once_per_interval_or_on_request_and_only_peeks() {
        let mut panel = MemoryPanel::default();
        let start = Instant::now();
        let reads = std::cell::Cell::new(0);
        let read = |high_water: HighWaterRead| {
            assert_eq!(high_water, HighWaterRead::Peek);
            reads.set(reads.get() + 1);
            snapshot(Vec::new(), 1024)
        };
        assert!(panel.snapshot().is_none());
        assert!(panel.refresh_with(start, read));
        assert!(panel.snapshot().is_some());
        assert_eq!(panel.sections(), memory_sections(panel.snapshot().unwrap()));
        // The Streaming tab's SH pool rows are formatted with the read, not
        // per draw.
        assert_eq!(
            panel.sh_pool_rows(),
            pool_rows(&panel.snapshot().unwrap().pools)
        );
        assert!(!panel.sh_pool_rows().is_empty());
        assert!(!panel.refresh_with(start + Duration::from_millis(999), read));
        assert_eq!(reads.get(), 1);
        panel.request_refresh();
        assert!(panel.refresh_with(start + Duration::from_millis(999), read));
        assert!(!panel.refresh_with(start + Duration::from_millis(1_500), read));
        assert!(panel.refresh_with(start + Duration::from_millis(1_999), read));
        assert_eq!(reads.get(), 3);
    }

    // A panel read peeks: a window's peak survives it untouched.
    #[test]
    fn memory_panel_read_leaves_the_high_water_baseline() {
        let high_water = HighWater::new();
        high_water.observe(3_000);
        let current = 1_000;
        let mut panel = MemoryPanel::default();
        for second in 0..3 {
            panel.request_refresh();
            panel.refresh_with(Instant::now() + Duration::from_secs(second), |read| {
                snapshot(Vec::new(), high_water.read(read, current))
            });
        }
        assert_eq!(high_water.take(current), 3_000);
    }
}
