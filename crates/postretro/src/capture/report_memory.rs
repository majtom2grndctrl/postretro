// The capture report's memory block: the renderer's memory snapshot, stamped as a
// static pose and with the SH streaming mode it was taken under.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting) · §7.8

use postretro_memory::MemorySnapshot;
use serde::{Deserialize, Serialize};

/// What the snapshot was taken at: one fixed camera after the capture's
/// preload and sample frames, never play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum CapturePose {
    StaticPose,
}

/// How the level's SH reached the device when the snapshot was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum CaptureShStreaming {
    /// The level streams SH, which static capture reads only in sync-proof
    /// mode (`require_sync_proof_mode`): reads on the frame thread.
    SyncProof,
    /// The level streams no SH: it loads its SH whole, or has none.
    NotStreamed,
}

impl CaptureShStreaming {
    /// The stamp for a capture that did or did not open an SH streaming
    /// session; capture opens one only after the sync-proof gate passed.
    pub(super) const fn for_session(streams: bool) -> Self {
        if streams {
            Self::SyncProof
        } else {
            Self::NotStreamed
        }
    }
}

/// The `memory` block: the snapshot as every memory reader renders it,
/// with the capture's stamps beside it so a reader can never take it for
/// play.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CaptureMemoryReport {
    pose: CapturePose,
    sh_streaming: CaptureShStreaming,
    snapshot: MemorySnapshot,
}

impl CaptureMemoryReport {
    pub(super) fn new(snapshot: MemorySnapshot, sh_streaming: CaptureShStreaming) -> Self {
        Self {
            pose: CapturePose::StaticPose,
            sh_streaming,
            snapshot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level_load::test_support::offscreen_renderer_sized_or_skip;
    use crate::render::MemoryReads;
    use postretro_memory::HighWaterRead;
    use postretro_renderer::OFFSCREEN_SWAPCHAIN_ABSENT;
    use serde_json::Value;

    fn block_json(snapshot: MemorySnapshot, sh_streaming: CaptureShStreaming) -> Value {
        serde_json::to_value(CaptureMemoryReport::new(snapshot, sh_streaming))
            .expect("the memory block serializes")
    }

    fn assert_source_and_scope(total: &Value) {
        assert!(total["source"]["kind"].is_string(), "{total}");
        for field in ["extent", "platform", "build_profile"] {
            assert!(total["scope"][field].is_string(), "{field}: {total}");
        }
    }

    // A capture's block names static pose, and names sync-proof streaming
    // only on a level whose SH streams. Every total carries its source and
    // scope; `unattributed` is a signed byte count or unavailable with its
    // reason; host rows are the process's, this test's own row among them.
    #[test]
    fn capture_memory_block_stamps() {
        let test = "capture_memory_block_stamps";
        let Some(renderer) = offscreen_renderer_sized_or_skip(test, 32, 32) else {
            return;
        };
        let row = postretro_memory::HostRow::new("test: capture memory block", "stamped row");
        row.set_reserved(4096);

        assert_eq!(
            CaptureShStreaming::for_session(true),
            CaptureShStreaming::SyncProof
        );
        assert_eq!(
            CaptureShStreaming::for_session(false),
            CaptureShStreaming::NotStreamed
        );
        let streamed = block_json(renderer.memory_snapshot(), CaptureShStreaming::SyncProof);
        assert_eq!(streamed["pose"], "static-pose");
        assert_eq!(streamed["sh_streaming"], "sync-proof");
        let whole = block_json(renderer.memory_snapshot(), CaptureShStreaming::NotStreamed);
        assert_eq!(whole["pose"], "static-pose");
        assert_eq!(whole["sh_streaming"], "not-streamed");
        assert!(
            !whole.to_string().contains("sync-proof"),
            "a level whose SH does not stream never names sync-proof: {whole}"
        );

        let snapshot = &streamed["snapshot"];
        let ledger = &snapshot["ledger_total"];
        assert_source_and_scope(ledger);
        assert_eq!(ledger["source"]["kind"], "ledger");
        let independent = snapshot["independent_totals"]
            .as_array()
            .expect("independent totals are listed");
        assert!(!independent.is_empty());
        for total in independent {
            assert_source_and_scope(total);
        }
        let unattributed = &snapshot["unattributed"]["total"];
        assert_source_and_scope(unattributed);
        assert_eq!(unattributed["source"]["kind"], "unattributed");
        // `unattributed` names the independent total it was taken from: the
        // allocator report on DX12 and Vulkan, the Metal device's on Metal.
        let named = unattributed["source"]
            .get("independent")
            .filter(|source| !source.is_null());
        let taken_from = named.map(|source| {
            independent
                .iter()
                .find(|total| total["source"] == *source)
                .expect("the total unattributed names is listed")
        });
        match (
            unattributed["amount"]["bytes"].as_i64(),
            taken_from.map(|total| total["amount"]["bytes"].as_i64()),
        ) {
            // Signed and unclamped: that total less the ledger's.
            (Some(difference), Some(Some(independent))) => assert_eq!(
                difference,
                independent - ledger["amount"]["bytes"].as_i64().expect("ledger bytes"),
            ),
            (None, None) => assert!(
                unattributed["amount"]["unavailable"]["reason"]
                    .as_str()
                    .is_some_and(|reason| !reason.is_empty()),
                "unavailable names its reason: {unattributed}"
            ),
            pair => panic!("unattributed and the total it names disagree: {pair:?}"),
        }

        let own: Vec<&Value> = snapshot["host_rows"]
            .as_array()
            .expect("host rows are listed")
            .iter()
            .filter(|reading| reading["owner"] == "test: capture memory block")
            .collect();
        assert_eq!(own.len(), 1, "this test's host row: {own:?}");
        assert_eq!(own[0]["name"], "stamped row");
        assert_eq!(own[0]["reserved_bytes"], 4096);

        // The block lists its pools, and with the session's mandatory set
        // passed (`PreparedCapture::memory_report`) every SH dense and sparse
        // row prices it in bytes, never unavailable. This renderer has no
        // level, so its list is empty; a streamed level's rows are proven in
        // the renderer's own `sh_mandatory_bytes_are_physical`.
        let mandatory = [0_u32];
        let priced = block_json(
            renderer.memory_snapshot_with(MemoryReads {
                sh_mandatory_clusters: Some(&mandatory),
                high_water: HighWaterRead::Peek,
            }),
            CaptureShStreaming::SyncProof,
        );
        let pools = priced["snapshot"]["pools"]
            .as_array()
            .expect("pools are listed");
        let sh_rows = pools
            .iter()
            .filter(|pool| {
                matches!(
                    pool["pool"]["kind"].as_str(),
                    Some("sh_dense" | "sh_sparse")
                )
            })
            .flat_map(|pool| pool["rows"].as_array().expect("rows are listed"));
        for row in sh_rows {
            assert!(row["mandatory"]["bytes"].is_i64(), "{row}");
        }
        eprintln!("[MemoryProof] capture memory block stamped; ran on GPU");
    }

    // The capture renderer has no surface: its block reports the swapchain
    // absent with the offscreen reason and no bytes, never bytes derived from
    // the retained surface configuration.
    #[test]
    fn offscreen_capture_reports_swapchain_absent() {
        let test = "offscreen_capture_reports_swapchain_absent";
        let Some(renderer) = offscreen_renderer_sized_or_skip(test, 64, 48) else {
            return;
        };
        let json = block_json(renderer.memory_snapshot(), CaptureShStreaming::NotStreamed);
        let swapchain = &json["snapshot"]["swapchain"];
        assert_eq!(swapchain["state"], "absent", "{swapchain}");
        assert_eq!(swapchain["reason"], OFFSCREEN_SWAPCHAIN_ABSENT);
        assert!(swapchain.get("bytes").is_none(), "{swapchain}");
        let gap = json["snapshot"]["named_gaps"]
            .as_array()
            .expect("named gaps are listed")
            .iter()
            .find(|gap| gap["name"] == "swapchain")
            .expect("the swapchain gap is named");
        assert_eq!(gap["treatment"]["treatment"], "absent");
        assert_eq!(gap["treatment"]["reason"], OFFSCREEN_SWAPCHAIN_ABSENT);
        eprintln!("[MemoryProof] offscreen capture names the swapchain absent; ran on GPU");
    }
}
