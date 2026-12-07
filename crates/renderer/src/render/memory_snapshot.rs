// The renderer's memory snapshot: ledger rows by family and lifetime, the swapchain's
// derived row, host rows, independent device totals and the named gaps, built on demand.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::{
    BuildProfile, Extent, Family, GapTreatment, HighWaterRead, MemorySnapshot, NamedGap, Pool,
    Scope, SnapshotParts, Source, SwapchainRow, Total,
};

use super::Renderer;

/// What a snapshot's reader brings beside the renderer's own state.
#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryReads<'a> {
    /// The SH controller's mandatory targets, which price the SH pools'
    /// mandatory rows; `None` reports them unavailable. The lightmap pool's
    /// mandatory set is the renderer's own.
    pub sh_mandatory_clusters: Option<&'a [u32]>,
    /// [`HighWaterRead::TakeWindow`] only from the playback window snapshot:
    /// every other reader peeks and moves no baseline, the pools' high-water
    /// and the ledger's peaks alike.
    pub high_water: HighWaterRead,
}

/// Why an offscreen renderer reports no swapchain row.
pub const OFFSCREEN_SWAPCHAIN_ABSENT: &str =
    "offscreen capture has no surface, so it creates no swapchain";

/// Why a Metal device total is unavailable in a build without the read.
#[cfg(any(test, not(all(target_os = "macos", feature = "dev-tools"))))]
const METAL_NEEDS_DEV_TOOLS: &str =
    "the Metal device's currentAllocatedSize is read only in builds with the dev-tools feature";

/// The swapchain's derived row from the surface configuration just applied:
/// its extent and format times `desired_maximum_frame_latency + 1` images, a
/// count the driver chooses and the row states as assumed.
pub(super) fn swapchain_row(config: &wgpu::SurfaceConfiguration) -> SwapchainRow {
    // Swapchain formats are uncompressed colour, one block per texel.
    let bytes_per_texel = config.format.block_copy_size(None).map_or(4, u64::from);
    SwapchainRow::derived(
        config.width,
        config.height,
        format!("{:?}", config.format),
        bytes_per_texel,
        config.desired_maximum_frame_latency + 1,
    )
}

impl Renderer {
    /// What the device holds now, by family and lifetime, with the
    /// swapchain, host rows, independent totals and `unattributed`. Builds
    /// on demand (it allocates); never call it per frame. Pool rows peek
    /// at their high-water and report SH mandatory unavailable; see
    /// [`Self::memory_snapshot_with`].
    pub fn memory_snapshot(&self) -> MemorySnapshot {
        self.memory_snapshot_with(MemoryReads::default())
    }

    /// [`Self::memory_snapshot`] with the reader's inputs: the SH mandatory
    /// set, and whether this read closes a high-water window.
    pub fn memory_snapshot_with(&self, reads: MemoryReads<'_>) -> MemorySnapshot {
        let ledger = self.device.ledger();
        let backend = self.device.adapter_info().backend;
        let scope = device_scope(backend);
        // The two reads are not atomic. Totals first: a resource the upload
        // thread creates between them (mid-load) counts in the ledger and
        // not yet in the total, so `unattributed` can read low by it. The
        // other order would read high by the same bytes, which looks like
        // memory nothing claims.
        let independent_totals = independent_totals(&self.device, backend, &scope);
        let summary = ledger.summary_with(reads.high_water);
        MemorySnapshot::build(
            summary,
            SnapshotParts {
                unix_ms: unix_ms(),
                independent_totals,
                device_scope: scope,
                named_gaps: named_gaps(&self.swapchain),
                swapchain: self.swapchain.clone(),
                // Host memory is the process's: every owner's row, the
                // engine's as well as the renderer's, read now.
                host_rows: postretro_memory::host_readings(),
                pools: self.pool_rows(reads),
            },
        )
    }

    /// The active level's streaming pools: SH dense and sparse, then the
    /// lightmap and mask pools. None without a level.
    fn pool_rows(&self, reads: MemoryReads<'_>) -> Vec<Pool> {
        let mut pools = self.sh_pool_rows(reads);
        pools.extend(self.lightmap_pool_rows(reads.high_water));
        pools
    }

    /// The active level's SH pool rows alone, as [`Self::memory_snapshot_with`]
    /// lists them: the SH streaming window event's narrow read at its close.
    /// Allocates; never per frame. Empty without a level or streamed SH.
    pub fn sh_pool_rows(&self, reads: MemoryReads<'_>) -> Vec<Pool> {
        self.full
            .as_ref()
            .and_then(|full| full.level.as_ref())
            .and_then(|level| level.sh_streaming.as_ref())
            .map_or_else(Vec::new, |sh| {
                sh.pool_rows(reads.sh_mandatory_clusters, reads.high_water)
            })
    }

    /// The active level's lightmap and mask pool rows alone, as
    /// [`Self::memory_snapshot_with`] lists them: the lightmap streaming
    /// window event's narrow read at its close. Allocates; never per frame.
    /// Empty without a level or a streamed lightmap.
    pub fn lightmap_pool_rows(&self, high_water: HighWaterRead) -> Vec<Pool> {
        self.full
            .as_ref()
            .and_then(|full| full.level.as_ref())
            .map_or_else(Vec::new, |level| {
                level.lightmap_resources.stream_pool_rows(high_water)
            })
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Device extent. On Metal the independent total's device is the shared
/// `MTLDevice`, wider than this wgpu device; `unattributed.covers` names what
/// that adds.
fn device_scope(backend: wgpu::Backend) -> Scope {
    Scope {
        extent: Extent::Device,
        platform: format!("{backend:?}").to_lowercase(),
        build_profile: BuildProfile::current(),
    }
}

/// Every total read from outside the ledger: the allocator report's
/// allocated and reserved bytes, and on Metal the device's own figure.
fn independent_totals(device: &wgpu::Device, backend: wgpu::Backend, scope: &Scope) -> Vec<Total> {
    let mut totals = allocator_totals(device.generate_allocator_report(), scope).to_vec();
    if backend == wgpu::Backend::Metal {
        totals.push(metal_total(device, scope));
    }
    totals
}

fn allocator_totals(report: Option<wgpu::AllocatorReport>, scope: &Scope) -> [Total; 2] {
    match report {
        Some(report) => [
            Total::unsigned_bytes(
                Source::AllocatorAllocated,
                scope.clone(),
                report.total_allocated_bytes,
            ),
            Total::unsigned_bytes(
                Source::AllocatorReserved,
                scope.clone(),
                report.total_reserved_bytes,
            ),
        ],
        None => {
            let reason = format!("wgpu gives no allocator report on {}", scope.platform);
            [
                Total::unavailable(Source::AllocatorAllocated, scope.clone(), reason.clone()),
                Total::unavailable(Source::AllocatorReserved, scope.clone(), reason),
            ]
        }
    }
}

#[cfg(all(target_os = "macos", feature = "dev-tools"))]
fn metal_total(device: &wgpu::Device, scope: &Scope) -> Total {
    match metal_allocated_bytes(device) {
        Some(bytes) => Total::unsigned_bytes(Source::MetalDevice, scope.clone(), bytes),
        None => Total::unavailable(
            Source::MetalDevice,
            scope.clone(),
            "the device has no Metal device behind it",
        ),
    }
}

#[cfg(not(all(target_os = "macos", feature = "dev-tools")))]
fn metal_total(_device: &wgpu::Device, scope: &Scope) -> Total {
    metal_total_without_dev_tools(scope)
}

/// What a Metal device's total reads in a build without the read.
#[cfg(any(test, not(all(target_os = "macos", feature = "dev-tools"))))]
fn metal_total_without_dev_tools(scope: &Scope) -> Total {
    Total::unavailable(Source::MetalDevice, scope.clone(), METAL_NEEDS_DEV_TOOLS)
}

/// The Metal device's `currentAllocatedSize`: every resource the `MTLDevice`
/// allocated, as Metal counts it, for every wgpu device sharing it and the
/// swapchain's drawables included. `None` when the device is not Metal.
#[cfg(all(target_os = "macos", feature = "dev-tools"))]
fn metal_allocated_bytes(device: &wgpu::Device) -> Option<u64> {
    use objc2_metal::MTLDevice as _;
    // SAFETY: `as_hal` requires that the raw handle is not used to break
    // wgpu's invariants: it must not be destroyed or used to free or alias
    // a resource wgpu tracks. This reads one property through the borrowed
    // handle while the guard is held and keeps nothing past it.
    let hal = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }?;
    Some(hal.raw_device().currentAllocatedSize() as u64)
}

/// The gaps outside the creation chokepoint, and how this snapshot counts each.
fn named_gaps(swapchain: &SwapchainRow) -> Vec<NamedGap> {
    let in_unattributed = |why: &str| GapTreatment::InUnattributed { why: why.into() };
    vec![
        NamedGap::new(
            "query_sets",
            GapTreatment::LedgerRows {
                family: Family::QuerySets,
            },
        ),
        NamedGap::new(
            "swapchain",
            match swapchain {
                SwapchainRow::Derived { bytes, .. } => GapTreatment::DerivedRow { bytes: *bytes },
                SwapchainRow::Absent { reason } => GapTreatment::Absent {
                    reason: reason.clone(),
                },
            },
        ),
        NamedGap::new(
            "glyphon",
            in_unattributed(
                "glyphon creates its glyph atlas textures and text buffers inside its own crate, \
                 past the creation chokepoint",
            ),
        ),
        NamedGap::new("egui_wgpu", egui_wgpu_gap()),
        NamedGap::new(
            "wgpu_staging",
            in_unattributed(
                "wgpu stages queue writes and buffer contents in its own buffers, which no \
                 renderer creation records",
            ),
        ),
        NamedGap::new(
            "driver_padding",
            in_unattributed(
                "the driver's alignment and placement padding beyond the bytes each resource \
                 requested",
            ),
        ),
    ]
}

#[cfg(feature = "dev-tools")]
fn egui_wgpu_gap() -> GapTreatment {
    GapTreatment::InUnattributed {
        why: "egui-wgpu creates the debug panel's textures and buffers inside its own crate, \
              past the creation chokepoint"
            .into(),
    }
}

#[cfg(not(feature = "dev-tools"))]
fn egui_wgpu_gap() -> GapTreatment {
    GapTreatment::Absent {
        reason: "the debug panel is built only with the dev-tools feature".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_memory::Amount;

    fn surface_config(width: u32, height: u32) -> wgpu::SurfaceConfiguration {
        wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Bgra8UnormSrgb,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            desired_maximum_frame_latency: 2,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        }
    }

    #[test]
    fn swapchain_row_tracks_configured_extent() {
        let mut config = surface_config(1280, 720);
        let first = swapchain_row(&config);
        assert_eq!(
            first,
            SwapchainRow::Derived {
                width: 1280,
                height: 720,
                format: "Bgra8UnormSrgb".into(),
                image_count: 3,
                image_count_assumed: true,
                bytes: 1280 * 720 * 4 * 3,
            }
        );
        config.width = 1920;
        config.height = 1080;
        config.desired_maximum_frame_latency = 1;
        assert_eq!(swapchain_row(&config).bytes(), Some(1920 * 1080 * 4 * 2));
    }

    #[test]
    fn metal_total_unavailable_names_dev_tools() {
        let scope = device_scope(wgpu::Backend::Metal);
        let total = metal_total_without_dev_tools(&scope);
        assert_eq!(total.source, Source::MetalDevice);
        assert_eq!(total.scope.platform, "metal");
        match &total.amount {
            Amount::Unavailable { reason } => assert!(reason.contains("dev-tools"), "{reason}"),
            amount => panic!("expected unavailable, got {amount:?}"),
        }
    }

    #[test]
    fn allocator_totals_name_both_figures_or_why_neither_exists() {
        let scope = device_scope(wgpu::Backend::Gl);
        let [allocated, reserved] = allocator_totals(None, &scope);
        assert_eq!(allocated.source, Source::AllocatorAllocated);
        assert_eq!(reserved.source, Source::AllocatorReserved);
        for total in [&allocated, &reserved] {
            assert_eq!(total.bytes_value(), None);
            assert!(
                matches!(&total.amount, Amount::Unavailable { reason } if reason.contains("gl"))
            );
        }
    }

    #[test]
    fn named_gaps_cover_every_gap_the_crate_names() {
        let gaps = named_gaps(&SwapchainRow::absent(OFFSCREEN_SWAPCHAIN_ABSENT));
        let names: Vec<&str> = gaps.iter().map(|gap| gap.name.as_str()).collect();
        assert_eq!(names, postretro_memory::NAMED_GAPS);
    }
}
