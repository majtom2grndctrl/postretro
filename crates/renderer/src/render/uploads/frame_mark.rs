// Playback frame marks: a debug group naming the playback frame index and the
// marked site around each frame's drain and frame encoders, so a GPU trace
// reduces per frame.
// See: context/lib/rendering_pipeline.md §12

use std::fmt::Write as _;

use super::MarkSite;

/// Each marked site and its name in the label; a site's position is its
/// label slot. The site rides in the label because wgpu's Metal backend
/// relabels the last command buffer of every submit "(wgpu internal) Signal",
/// so a trace reducer cannot always tell a drain from its command buffer's
/// label.
const SITES: [(MarkSite, &str); 4] = [
    (MarkSite::LightmapDrain, "lightmap"),
    (MarkSite::ShUploads, "sh"),
    (MarkSite::ProbeInstalls, "probe"),
    (MarkSite::Frame, "frame"),
];

/// The longest label, `pr-frame <u64::MAX> <longest site>`: every label is
/// sized to it up front, so no frame index reallocates one mid-route.
const LABEL_CAPACITY: usize =
    "pr-frame ".len() + (u64::MAX.ilog10() + 1) as usize + " ".len() + longest_site_name();

const fn longest_site_name() -> usize {
    let mut longest = 0;
    let mut index = 0;
    while index < SITES.len() {
        if SITES[index].1.len() > longest {
            longest = SITES[index].1.len();
        }
        index += 1;
    }
    longest
}

/// `site`'s label slot: its position in [`SITES`].
fn slot(site: MarkSite) -> usize {
    SITES
        .iter()
        .position(|(listed, _)| *listed == site)
        .expect("every mark site is listed in SITES")
}

/// The current playback frame's debug-group labels, one per marked site.
/// Each is formatted into its own `String`, sized at construction for the
/// longest label, so a mark never allocates.
#[derive(Debug)]
pub(crate) struct FrameMark {
    labels: [String; SITES.len()],
    active: bool,
}

impl Default for FrameMark {
    fn default() -> Self {
        Self {
            labels: std::array::from_fn(|_| String::with_capacity(LABEL_CAPACITY)),
            active: false,
        }
    }
}

impl FrameMark {
    /// `Some(k)` labels every marked encoder `pr-frame <k> <site>`, with
    /// `<site>` one of `lightmap`, `sh`, `probe` or `frame`, until the next set;
    /// `None` leaves every encoder unmarked.
    pub(crate) fn set(&mut self, frame: Option<u64>) {
        for ((_, name), label) in SITES.iter().zip(self.labels.iter_mut()) {
            label.clear();
            if let Some(frame) = frame {
                write!(label, "pr-frame {frame} {name}").expect("string write");
            }
        }
        self.active = frame.is_some();
    }

    pub(crate) fn label(&self, site: MarkSite) -> Option<&str> {
        self.active.then_some(self.labels[slot(site)].as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_mark_labels_the_playback_frame_and_site_and_clears_to_unmarked() {
        let mut mark = FrameMark::default();
        for (site, _) in SITES {
            assert_eq!(mark.label(site), None, "a renderer starts unmarked");
        }
        mark.set(Some(7));
        assert_eq!(
            mark.label(MarkSite::LightmapDrain),
            Some("pr-frame 7 lightmap")
        );
        assert_eq!(mark.label(MarkSite::ShUploads), Some("pr-frame 7 sh"));
        assert_eq!(
            mark.label(MarkSite::ProbeInstalls),
            Some("pr-frame 7 probe")
        );
        assert_eq!(mark.label(MarkSite::Frame), Some("pr-frame 7 frame"));
        mark.set(Some(1_234));
        assert_eq!(mark.label(MarkSite::ShUploads), Some("pr-frame 1234 sh"));
        mark.set(None);
        for (site, _) in SITES {
            assert_eq!(mark.label(site), None, "playback inactive marks nothing");
        }
    }

    // Regression: labels grew on frame 0 and reallocated at frame 1000,
    // mid-route.
    #[test]
    fn frame_mark_reuses_its_label_storage_from_frame_zero_to_u64_max() {
        let mut mark = FrameMark::default();
        let storage = mark.labels.each_ref().map(|label| label.as_ptr());
        let capacity = mark.labels.each_ref().map(String::capacity);
        for frame in [0, 9, 10, 999, 1_000, u64::MAX] {
            mark.set(Some(frame));
            assert_eq!(
                mark.labels.each_ref().map(|label| label.as_ptr()),
                storage,
                "frame {frame}: no label reallocates"
            );
            assert_eq!(mark.labels.each_ref().map(String::capacity), capacity);
        }
        assert_eq!(
            mark.label(MarkSite::Frame),
            Some("pr-frame 18446744073709551615 frame")
        );
    }

    /// Marking brackets an encoder in a debug group; it never renames one,
    /// so per-encoder trace reducers group as they always have.
    // Reads source text, so a reflow of those descriptors would trip it.
    #[test]
    fn marked_encoders_keep_their_labels() {
        for (source, label) in [
            (
                include_str!("../../lighting/lightmap/stream/landing.rs"),
                "SLICE_LABEL: &str = \"Streamed Lightmap Drain\"",
            ),
            (
                include_str!("../sh_streaming/landing.rs"),
                "SH_SLICE_LABEL: &str = \"Streamed SH Upload Copies\"",
            ),
            (
                include_str!("../reflection_probe_streaming/landing.rs"),
                "INSTALL_LABEL: &str = \"Streamed Probe Installs\"",
            ),
            (
                include_str!("../renderer_render_frame.rs"),
                "label: Some(\"Frame Encoder\")",
            ),
            (
                include_str!("../sh_streaming/gpu/growth/whole.rs"),
                "label: Some(\"Streamed SH Dense Atlas Growth Copy\")",
            ),
            (
                include_str!("../sh_streaming/gpu/growth/whole.rs"),
                "label: Some(\"Streamed SH Sparse Pool Growth Copy\")",
            ),
        ] {
            assert!(source.contains(label), "{label}");
        }
    }

    /// Marked and unmarked encoders both finish and submit without a
    /// validation error: the group is pushed only while marked, and every
    /// push is popped before `finish`.
    #[test]
    fn upload_queue_frame_mark_brackets_an_encoder_only_while_marked() {
        let Some(ctx) = crate::render::gpu_test_harness::gpu_or_skip(
            "upload_queue_frame_mark_brackets_an_encoder_only_while_marked",
        ) else {
            return;
        };
        let queue = crate::render::uploads::UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame mark test buffer"),
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        for frame in [Some(3), None] {
            queue.set_frame_mark(frame);
            let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut encoder = ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("frame mark test encoder"),
                });
            let marked = queue.open_frame_mark(&mut encoder, super::super::MarkSite::Frame);
            assert_eq!(marked, frame.is_some(), "pushed only while marked");
            encoder.clear_buffer(&buffer, 0, None);
            queue.close_frame_mark(&mut encoder, super::super::MarkSite::Frame, marked);
            queue.submit(std::iter::once(encoder.finish()));
            let error = pollster::block_on(scope.pop());
            assert!(error.is_none(), "frame {frame:?}: {error:?}");
        }
    }
}
