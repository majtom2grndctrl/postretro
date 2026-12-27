// A streamed level whose residents lie scattered over more layers than they need, and the checks of its pools byte for byte through the block table the GPU holds.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use std::collections::BTreeSet;

use postretro_render_cpu::lightmap_pool::{
    BLOCK_TABLE_ENTRY_BYTES, BLOCK_TABLE_ENTRY_WORDS, BlockTableEntry, MaskAddresses, PoolResize,
};

use super::super::super::pool::{PoolPlane, block_region_writes};
use super::super::LightmapPoolResize;
use super::*;

/// Four blocks that take a layer each, four that fit two to a layer once those
/// are gone, four small ones down to one texel block, and three more of the
/// second kind for the band.
pub(super) const SCATTERED: [(u32, u32); 15] = [
    (WIDE, 1100),
    (WIDE, 1100),
    (WIDE, 1100),
    (WIDE, 1100),
    (WIDE, 940),
    (1100, 900),
    (1032, 948),
    (1200, 800),
    (4, 4),
    (12, 64),
    (260, 132),
    (64, 12),
    (WIDE, 948),
    (WIDE, 944),
    (WIDE, 936),
];
/// The blocks that stay mandatory, one of them installed last.
pub(super) const KEPT: std::ops::Range<u32> = 4..12;
pub(super) const LAST: u32 = 10;
pub(super) const BAND: std::ops::Range<u32> = 12..15;

/// Each pool's layers as a scattered level starts, and the fewest its
/// mandatory residents fit in: a block stores two planes of its own extent.
pub(super) const WIDE_OPEN: PerPool<u32> = PerPool {
    lightmap: 4,
    mask: 8,
};
pub(super) const TIGHT: PerPool<u32> = PerPool {
    lightmap: 2,
    mask: 4,
};

/// Both pools' textures and the block table, on the ledger.
pub(super) const POOL_LABELS: [&str; 4] = [
    "Lightmap Irradiance Pool",
    "Lightmap Direction Pool",
    "Shadowmask Pool",
    "Lightmap Block Table (streamed)",
];

/// The drains that scatter [`KEPT`], less [`LAST`], over every layer, with
/// `band` in the room the first four blocks leave.
pub(super) fn scatter(fixture: &BlockFixture, band_blocks: &[u32]) -> Vec<LightmapDrainBatch> {
    let ready = |blocks: &[u32]| -> Vec<_> {
        blocks
            .iter()
            .map(|&block| prepared(fixture, 1, block))
            .collect()
    };
    let first: Vec<u32> = (0..4).collect();
    let kept: Vec<u32> = KEPT.filter(|&block| block != LAST).collect();
    vec![
        batch(
            1,
            Some(first.iter().map(|&b| mandatory(b)).collect()),
            vec![],
            ready(&first),
        ),
        batch(1, None, KEPT.map(mandatory).collect(), ready(&kept)),
        LightmapDrainBatch {
            target_remove: first,
            ..batch(
                1,
                None,
                band_blocks.iter().map(|&b| band(b, b)).collect(),
                ready(band_blocks),
            )
        },
    ]
}

/// A scattered [`Stream`], [`LAST`] targeted and not offered, and the blocks
/// resident in it. Layouts are planned as play plans them, off the drain.
pub(super) fn scattered(test: &str, band_blocks: &[u32]) -> Option<(Stream, BTreeSet<u32>)> {
    let mut stream = Stream::sized(test, &SCATTERED, WIDE_OPEN, u32::MAX)?;
    stream.state.model.plan_off_thread();
    let mut residents = BTreeSet::new();
    for batch in scatter(&stream.fixture, band_blocks) {
        let outcome = stream.drain(batch);
        assert!(!outcome.held && outcome.deferred.is_empty());
        follow(&mut residents, &outcome);
    }
    let kept = KEPT.filter(|&block| block != LAST);
    assert!(
        residents
            .iter()
            .copied()
            .eq(kept.chain(band_blocks.iter().copied()))
    );
    let layers: BTreeSet<u32> = (4..8)
        .map(|block| stream.state.model().placement(block).unwrap().layer)
        .collect();
    assert_eq!(layers.len(), 4, "one large block a layer");
    Some((stream, residents))
}

/// What the drains reported resident, told apart from the model's own word.
pub(super) fn follow(residents: &mut BTreeSet<u32>, outcome: &LightmapDrainOutcome) {
    residents.extend(&outcome.installed);
    for evicted in &outcome.evicted {
        residents.remove(evicted);
    }
}

impl Stream {
    /// Ask for exactly `layers`, as a bound that sizes to them would: these
    /// pools are smaller than any the sizing floor lets a bound ask for.
    pub(super) fn ask(&mut self, kind: PoolKind, layers: PoolResize) {
        let resize = match layers {
            PoolResize::Shrink(layers) => LightmapPoolResize::Shrink(layers),
            PoolResize::Regrow(layers) => LightmapPoolResize::Regrow(layers),
        };
        assert!(self.state.ask_layers(kind, resize, layers));
    }

    /// Drain empty batches until every old generation has left the pools.
    pub(super) fn drain_out_retiring(&mut self) {
        while PoolKind::ALL
            .iter()
            .any(|&kind| self.state.model().retiring(kind))
        {
            self.ctx
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll stream test device");
            let batch = self.delta(vec![], vec![], vec![]);
            self.drain(batch);
        }
    }

    pub(super) fn live(&self, kind: PoolKind) -> &super::super::textures::PoolTextures {
        &self.state.pools[kind].as_ref().expect("both pools").live
    }

    /// Every resident block's texels sit whole in the live pools at the
    /// addresses the GPU's own table gives, and only `residents` have an
    /// address. In each pool `clean` names, every other texel, the spare's
    /// among them, is zero.
    pub(super) fn assert_pools_hold(&self, residents: &BTreeSet<u32>, clean: PerPool<bool>) {
        let table = self.table();
        let mut regions = Vec::new();
        for (block, payload) in self.fixture.payloads.iter().enumerate() {
            let entry = table_entry(&table, block as u32);
            let BlockTableEntry::Resident {
                addresses,
                width,
                height,
                mask_extents,
            } = entry
            else {
                assert!(!residents.contains(&(block as u32)), "{block}: {entry:?}");
                continue;
            };
            assert!(residents.contains(&(block as u32)), "{block}: {entry:?}");
            let MaskAddresses::Planes(planes) = addresses.masks else {
                panic!("the fixture has a mask pool: {entry:?}");
            };
            let writes = block_region_writes(
                self.state.format,
                addresses.lightmap,
                planes,
                (width, height),
                mask_extents,
                payload,
            );
            regions.extend(writes.into_iter().map(|write| (block, write)));
        }
        for plane in [
            PoolPlane::Irradiance,
            PoolPlane::Direction,
            PoolPlane::Shadowmask,
        ] {
            let texture = self.live(plane.pool()).plane(plane);
            for layer in 0..texture.depth_or_array_layers() {
                let (mut bytes, pitch) = read_layer(&self.ctx, texture, layer);
                let here = regions
                    .iter()
                    .filter(|(_, write)| write.plane == plane && write.origin.z == layer);
                for (block, write) in here {
                    let (edge, _) = texture.format().block_dimensions();
                    let unit = write.bytes_per_row / write.extent.width.div_ceil(edge);
                    for row in 0..write.rows {
                        let at = ((write.origin.y / edge + row) * pitch
                            + write.origin.x / edge * unit)
                            as usize;
                        let from = (row * write.bytes_per_row) as usize;
                        let width = write.bytes_per_row as usize;
                        assert!(
                            bytes[at..at + width] == write.data[from..from + width],
                            "block {block} {plane:?} row {row} at {:?}",
                            write.origin
                        );
                        bytes[at..at + width].fill(0);
                    }
                }
                if clean[plane.pool()] {
                    let zeros = vec![0; pitch as usize];
                    assert!(
                        bytes.chunks(pitch as usize).all(|row| row == zeros),
                        "{plane:?} layer {layer}: a texel no block holds is not zero"
                    );
                }
            }
        }
    }
}

fn table_entry(table: &[u8], block: u32) -> BlockTableEntry {
    let at = (block as usize + 1) * BLOCK_TABLE_ENTRY_BYTES;
    let entry = &table[at..at + BLOCK_TABLE_ENTRY_BYTES];
    let words: [u32; BLOCK_TABLE_ENTRY_WORDS] = std::array::from_fn(|word| {
        u32::from_ne_bytes(entry[word * 4..word * 4 + 4].try_into().unwrap())
    });
    BlockTableEntry::from_words(words)
}

/// One array layer's bytes, and the bytes of a row of texel blocks.
pub(super) fn read_layer(ctx: &GpuCtx, texture: &wgpu::Texture, layer: u32) -> (Vec<u8>, u32) {
    let (edge, _) = texture.format().block_dimensions();
    let unit = texture.format().block_copy_size(None).unwrap();
    let (pitch, rows) = (texture.width() / edge * unit, texture.height() / edge);
    let staged = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("pool layer readback"),
        size: u64::from(pitch) * u64::from(rows),
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staged,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: Some(rows),
            },
        },
        wgpu::Extent3d {
            width: texture.width(),
            height: texture.height(),
            depth_or_array_layers: 1,
        },
    );
    ctx.queue.submit([encoder.finish()]);
    (read_buffer(ctx, &staged), pitch)
}
