//! The probes' lane beside SH's and the lightmap's on one stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds)

use super::*;
use crate::render::stream_thread::{BuiltBatch, StreamJob};
use crate::render::uploads::stream_landing::StreamLanding;
use crate::render::uploads::{MarkSite, SliceBound, StagedUploads, StagingPool};

/// Another lane's batch: `records` records of 256 bytes into `target`.
struct FillJob {
    target: wgpu::Buffer,
    records: u64,
}

impl StreamJob for FillJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        let mut uploads = StagedUploads::from_scratch(scratch, 0);
        for record in 0..self.records {
            uploads
                .write_buffer(&self.target, record * 512, &[1; 256])
                .map_err(|error| error.to_string())?;
            uploads.end_record();
        }
        Ok(BuiltBatch {
            uploads,
            return_scratch: false,
        })
    }
}

// AC 4 (P5, the three-lane handshake): the lanes share one thread and wait on
// nothing of each other's. With SH's batch held by its landing bound, a ready
// probe batch lands; with a probe batch waiting behind the one that landed, a
// ready SH slice and a ready lightmap batch land. Each lane lands its own in
// request order, at most one probe batch a drain.
#[test]
fn no_resources_landing_holds_anothers() {
    let Some(mut rig) = Rig::new("no_resources_landing_holds_anothers", section(4, 0, 64)) else {
        return;
    };
    let target = rig.ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("other lanes' target"),
        size: 8192,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let lane = |site, bound: SliceBound| {
        let lane = rig.thread.open_lane(
            StagingPool::new(&rig.ctx.device),
            bound,
            "other lane",
            postretro_memory::HostRow::new("probe stream proof", "lane scratch"),
            &Default::default(),
        );
        StreamLanding::<u32>::new(Some(lane), bound, site)
    };
    let one_record = SliceBound {
        bytes: 256,
        copies: 1,
    };
    let whole = SliceBound {
        bytes: u64::MAX,
        copies: u32::MAX,
    };
    let mut sh = lane(MarkSite::ShUploads, one_record);
    let mut lightmap = lane(MarkSite::LightmapDrain, whole);
    let fill = |records| -> Option<Box<dyn StreamJob>> {
        Some(Box::new(FillJob {
            target: target.clone(),
            records,
        }))
    };
    let bounded = LandingPolicy::Bounded;

    // One frame asks for everything, the next too: SH's batch is three slices.
    let park = rig.thread.park();
    sh.request(fill(3), 0).unwrap();
    lightmap.request(fill(1), 0).unwrap();
    rig.water(play(1.0), &[], &[0]);
    lightmap.request(fill(1), 1).unwrap();
    rig.water(play(2.0), &[], &[1]);
    drop(park);
    rig.thread.wait_idle();

    // SH lands a slice and is held by its bound; the probes' first batch
    // lands, its second waits, and the lightmap's first still lands.
    assert!(
        sh.land(Some(&rig.queue), bounded, false)
            .unwrap()
            .is_empty()
    );
    assert!(sh.has_out(), "held by its landing bound");
    assert_eq!(rig.water(play(3.0), &[], &[]), [(0, true)]);
    assert_eq!(
        rig.pools.stream_requests_out(),
        1,
        "one probe batch a drain"
    );
    assert_eq!(
        lightmap.land_batches(Some(&rig.queue), bounded, 1).unwrap(),
        [0]
    );
    assert!(
        sh.land(Some(&rig.queue), bounded, false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(sh.log.len(), 2, "SH lands past a waiting probe batch");

    assert_eq!(rig.water(play(4.0), &[], &[]), [(1, true)]);
    assert_eq!(sh.land(Some(&rig.queue), bounded, false).unwrap(), [0]);
    assert_eq!(
        lightmap.land_batches(Some(&rig.queue), bounded, 1).unwrap(),
        [1]
    );

    // With the thread held on another lane's work, nothing of the probes'
    // makes an SH slice already built wait, nor the reverse.
    sh.request(fill(1), 1).unwrap();
    rig.thread.wait_idle();
    let park = rig.thread.park();
    rig.water(play(5.0), &[], &[2]);
    assert!(rig.water(play(6.0), &[], &[]).is_empty());
    assert_eq!(sh.land(Some(&rig.queue), bounded, false).unwrap(), [1]);
    drop(park);
    rig.thread.wait_idle();
    assert_eq!(rig.water(play(7.0), &[], &[]), [(2, true)]);
}
