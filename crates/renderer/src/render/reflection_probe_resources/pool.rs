// One class's probe pool: its slot-indexed colour and distance arrays, share table and sums, its flat level-id → slot map, and the writes that install or evict a probe's whole record.
// See: context/lib/resource_management.md §5.3 · context/lib/rendering_pipeline.md §4 (Reflection-probe residency), §7.3a

use bytemuck::Zeroable;

use crate::render::gpu_create::GpuCreate;
use crate::render::queue_writes::QueueWrites;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    ReflectionProbeClass, ReflectionProbesSection, WATER_PROBE_CEILING,
};
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_SUMS_BYTES, FluidProbeGpu, FluidProbeTableHeader, empty_probe_table,
    probe_table_header, world_probe_sums_bytes,
};
use postretro_render_cpu::reflection_probe_pool::{
    PROBE_SLOT_ENTRY_BYTES, ProbeEviction, ProbeInstallMode, ProbePlacement, ProbePlacements,
    ProbePoolBatch, ProbePoolWrite, ProbeSlotEntry, ProbeSlotMap, world_layer_edge,
    world_pool_layers,
};

use super::labels::ClassLabels;
use super::slot_tiles::{SlotLayout, TileArray, row_offset};
use super::tiles::ProbeRecordTiles;
use crate::render::reflection_probe_residency::ReflectionProbePoolOccupancy;
use crate::render::residency::{
    ResidencyAllocation, ResidencyAllocationShape, ResidencyAllocationState, sources, texture_row,
};
use postretro_level_format::SectionId;

/// Bytes of one map entry: a slot word and an install time per level probe.
const MAP_ENTRY_BYTES: u64 = PROBE_SLOT_ENTRY_BYTES as u64;

/// One class's pool. A pool of no slot binds 1×1 one-layer zero arrays, a
/// free table, zeroed sums and an all-non-resident map, which no face reads
/// past: every entry resolves to no probe.
pub(crate) struct ProbePool {
    class: ReflectionProbeClass,
    colour: GpuTexture,
    colour_view: wgpu::TextureView,
    distance: GpuTexture,
    distance_view: wgpu::TextureView,
    /// Slot-indexed rows under the class's header. Water: one uniform laid
    /// out at the water ceiling, which fluid fragments read; world: storage
    /// sized to the pool. Both storage too, for the sums pass.
    table: GpuBuffer,
    /// Slot-indexed per-lobe sums, rewritten by the sums pass on every frame
    /// with a probe-term draw. Water: one uniform at the water ceiling; world:
    /// storage sized to the pool. Never a table or a tile.
    sums: GpuBuffer,
    /// One entry per level probe: `RESIDENT | slot` and its install time, or
    /// zero. Readers resolve it in their vertex stage, from the face's
    /// binding alone, and the reflecting readers take its install fade there.
    map: GpuBuffer,
    slots: ProbeSlotMap,
    /// The class's compiled pool bound (section 54), 0 for the dummies.
    bound: u32,
    layout: SlotLayout,
    /// The sums pass's group over `sums` and `table`; `None` for a pool of
    /// no slot, which never dispatches.
    sums_group: Option<wgpu::BindGroup>,
}

/// A pool's arrays and table as a batch built off the frame thread writes
/// them: handles that keep each alive until the batch is built.
#[derive(Clone)]
pub(crate) struct ProbeInstallTargets {
    pub(crate) layout: SlotLayout,
    pub(crate) colour: GpuTexture,
    pub(crate) distance: GpuTexture,
    pub(crate) table: GpuBuffer,
}

/// What a pool is built over: the section its tiles come from (`None` for
/// the dummies) and its slot count.
pub(super) struct PoolShape<'a> {
    pub section: Option<&'a ReflectionProbesSection>,
    pub class: ReflectionProbeClass,
    pub slots: usize,
    pub format: Option<wgpu::TextureFormat>,
}

impl ProbePool {
    pub(super) fn new(
        device: &GpuDevice,
        queue: &dyn QueueWrites,
        shape: PoolShape<'_>,
        sums_layout: Option<&wgpu::BindGroupLayout>,
    ) -> Self {
        let PoolShape {
            section,
            class,
            slots,
            format,
        } = shape;
        let labels = ClassLabels::of(class);
        let probe_count = section.map_or(0, |section| section.probes.len());
        let tiles = section.zip(format).filter(|_| slots > 0);
        let (colour, distance, tile_dimension, colour_mip_count) = match tiles {
            Some((section, format)) => {
                let tiles = section.class_tiles(class);
                let (edge, layers) = match class {
                    ReflectionProbeClass::Water => (tiles.tile_dimension, slots as u32),
                    ReflectionProbeClass::World => (
                        world_layer_edge(tiles.tile_dimension),
                        world_pool_layers(slots),
                    ),
                };
                (
                    device.new_texture(&array_descriptor(
                        labels.colour,
                        format,
                        edge,
                        tiles.colour_mip_count,
                        layers,
                    )),
                    device.new_texture(&array_descriptor(
                        labels.distance,
                        wgpu::TextureFormat::R16Float,
                        edge,
                        1,
                        layers,
                    )),
                    tiles.tile_dimension,
                    tiles.colour_mip_count,
                )
            }
            None => (
                dummy_array(
                    device,
                    queue,
                    labels.colour_dummy,
                    wgpu::TextureFormat::Rgba16Float,
                ),
                dummy_array(
                    device,
                    queue,
                    labels.distance_dummy,
                    wgpu::TextureFormat::R16Float,
                ),
                0,
                0,
            ),
        };
        let slots = if tiles.is_some() { slots } else { 0 };
        if slots > 0 {
            for texture in [&colour, &distance] {
                queue.zero_new_layers(texture, 0..texture.depth_or_array_layers());
            }
        }
        let colour_view = array_view(&colour, labels.colour);
        let distance_view = array_view(&distance, labels.distance);
        let header = section.map_or(FluidProbeTableHeader::zeroed(), |section| {
            probe_table_header(section, class, slots)
        });
        let (rows, table_usage, sums_bytes, sums_usage) = match class {
            ReflectionProbeClass::Water => (
                WATER_PROBE_CEILING,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::STORAGE,
                FLUID_PROBE_SUMS_BYTES,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::UNIFORM,
            ),
            ReflectionProbeClass::World => (
                slots.max(1),
                wgpu::BufferUsages::STORAGE,
                world_probe_sums_bytes(slots),
                wgpu::BufferUsages::STORAGE,
            ),
        };
        let table = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(labels.table),
            contents: &empty_probe_table(header, rows),
            usage: test_readable(table_usage | wgpu::BufferUsages::COPY_DST),
        });
        // Zeroed below; the sums pass writes every resident slot's sums
        // before any fragment reads them.
        let sums = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some(labels.sums),
            size: sums_bytes as u64,
            usage: test_readable(sums_usage | wgpu::BufferUsages::COPY_DST),
            mapped_at_creation: false,
        });
        // Zeroed below: every probe non-resident.
        let map = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some(labels.map),
            size: probe_count.max(1) as u64 * MAP_ENTRY_BYTES,
            usage: test_readable(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST),
            mapped_at_creation: false,
        });
        for buffer in [&sums, &map] {
            queue.zero_new_buffer(buffer, 0..buffer.size());
        }
        let sums_group = sums_layout.filter(|_| slots > 0).map(|layout| {
            device.new_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(labels.sums_group),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: super::PROBE_SUMS_PASS_SUMS_BINDING,
                        resource: sums.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: super::PROBE_SUMS_PASS_TABLE_BINDING,
                        resource: table.as_entire_binding(),
                    },
                ],
            })
        });
        Self {
            class,
            colour,
            colour_view,
            distance,
            distance_view,
            table,
            sums,
            map,
            slots: ProbeSlotMap::new(probe_count, slots),
            bound: section.map_or(0, |section| match class {
                ReflectionProbeClass::Water => section.water_pool_bound,
                ReflectionProbeClass::World => section.world_pool_bound,
            }),
            layout: SlotLayout {
                class,
                tile_dimension,
                colour_mip_count,
                atlas_format: section
                    .map_or(IRRADIANCE_FORMAT_BC6H, |section| section.atlas_format),
            },
            sums_group,
        }
    }

    /// Evict each resident probe of `evict`, then install each of `install`
    /// into a free slot, all in one sequence of writes through `queue`
    /// ([`ProbeSlotMap::plan`]): an all-resident load's way in, where a
    /// streamed pool places ([`Self::place`]) and lands later. `records`
    /// holds each installed probe's record and its tiles, uploaded as stored.
    pub(crate) fn reside(
        &mut self,
        queue: &dyn QueueWrites,
        records: &dyn ProbeRecordTiles,
        evict: &[u32],
        install: &[u32],
        mode: ProbeInstallMode,
    ) -> ProbePoolBatch {
        let batch = self.slots.plan(evict, install, mode);
        for &write in &batch.writes {
            self.issue(queue, records, write);
        }
        batch
    }

    /// Give up and take slots for one streamed batch, writing nothing
    /// ([`ProbeSlotMap::place`]).
    pub(crate) fn place(&mut self, evict: &[u32], install: &[u32]) -> ProbePlacements {
        self.slots.place(evict, install)
    }

    /// Write `eviction`'s entry clear and row free, in its turn to land.
    pub(crate) fn land_eviction(&mut self, queue: &dyn QueueWrites, eviction: ProbeEviction) {
        for write in self.slots.land_eviction(eviction) {
            self.issue_frame_write(queue, write);
        }
    }

    /// Write the entry `placement` shows its probe by, its tiles and row
    /// landed, and return whether there is one: a probe that left its slot
    /// since it was placed gets none.
    pub(crate) fn land_placement(
        &mut self,
        queue: &dyn QueueWrites,
        placement: ProbePlacement,
        mode: ProbeInstallMode,
    ) -> bool {
        let Some(write) = self.slots.land_placement(placement, mode) else {
            return false;
        };
        self.issue_frame_write(queue, write);
        true
    }

    /// What a batch built off the frame thread writes this pool through.
    pub(crate) fn install_targets(&self) -> ProbeInstallTargets {
        ProbeInstallTargets {
            layout: self.layout,
            colour: self.colour.clone(),
            distance: self.distance.clone(),
            table: self.table.clone(),
        }
    }

    /// Bytes of one tile's colour chain and of its distance tile, as a
    /// streamed install must carry them; zeros for a pool of no slot.
    pub(crate) fn tile_bytes(&self) -> (usize, usize) {
        if self.slots.slot_count() == 0 {
            return (0, 0);
        }
        self.layout.tile_bytes()
    }

    fn issue(
        &self,
        queue: &dyn QueueWrites,
        records: &dyn ProbeRecordTiles,
        write: ProbePoolWrite,
    ) {
        match write {
            ProbePoolWrite::Tiles { probe, slot } => self.write_tiles(queue, records, probe, slot),
            ProbePoolWrite::Row { probe, slot } => queue.write_buffer(
                &self.table,
                row_offset(slot),
                bytemuck::bytes_of(&FluidProbeGpu::pack(records.record(probe), slot)),
            ),
            other => self.issue_frame_write(queue, other),
        }
    }

    /// Issue a write that carries no part of a record: the only ones a
    /// streamed pool makes on the frame thread.
    fn issue_frame_write(&self, queue: &dyn QueueWrites, write: ProbePoolWrite) {
        match write {
            ProbePoolWrite::ClearEntry { probe } => {
                self.write_entry(queue, probe, ProbeSlotEntry::NON_RESIDENT)
            }
            ProbePoolWrite::FreeRow { slot } => queue.write_buffer(
                &self.table,
                row_offset(slot),
                bytemuck::bytes_of(&FluidProbeGpu::free()),
            ),
            ProbePoolWrite::SetEntry { probe, entry } => self.write_entry(queue, probe, entry),
            ProbePoolWrite::Tiles { .. } | ProbePoolWrite::Row { .. } => {
                unreachable!("a record's writes go with its tiles")
            }
        }
    }

    fn write_entry(&self, queue: &dyn QueueWrites, probe: u32, entry: ProbeSlotEntry) {
        queue.write_buffer(
            &self.map,
            u64::from(probe) * MAP_ENTRY_BYTES,
            bytemuck::bytes_of(&entry),
        );
    }

    /// `probe`'s whole tile record into `slot`, uploaded as stored.
    fn write_tiles(
        &self,
        queue: &dyn QueueWrites,
        records: &dyn ProbeRecordTiles,
        probe: u32,
        slot: u32,
    ) {
        let chain = records.colour_chain(self.class, probe);
        let distance = records.distance(self.class, probe);
        for region in self.layout.regions(slot, chain, distance) {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: match region.array {
                        TileArray::Colour => &self.colour,
                        TileArray::Distance => &self.distance,
                    },
                    mip_level: region.mip,
                    origin: region.origin,
                    aspect: wgpu::TextureAspect::All,
                },
                region.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(region.bytes_per_row),
                    rows_per_image: Some(region.rows),
                },
                region.extent,
            );
        }
    }

    /// The colour array: one tile per layer (water) or four (world).
    pub(crate) fn colour_view(&self) -> &wgpu::TextureView {
        &self.colour_view
    }

    /// The distance array, in the colour array's layout.
    pub(crate) fn distance_view(&self) -> &wgpu::TextureView {
        &self.distance_view
    }

    /// The share table: the water uniform, or the world storage.
    pub(crate) fn table_binding(&self) -> wgpu::BindingResource<'_> {
        self.table.as_entire_binding()
    }

    /// The live-lighting sums: the water uniform, or the world storage.
    pub(crate) fn sums_binding(&self) -> wgpu::BindingResource<'_> {
        self.sums.as_entire_binding()
    }

    /// The level-id → slot map, read in readers' vertex stages.
    pub(crate) fn map_binding(&self) -> wgpu::BindingResource<'_> {
        self.map.as_entire_binding()
    }

    /// The map buffer itself, for a group built later than the pool.
    pub(crate) fn map_buffer(&self) -> &wgpu::Buffer {
        &self.map
    }

    /// The pool's slots and which probe each holds.
    pub(crate) fn slots(&self) -> &ProbeSlotMap {
        &self.slots
    }

    /// The pool's slots, resident slots and compiled bound, read now: an
    /// install or eviction moves the resident count.
    pub(super) fn occupancy(&self) -> ReflectionProbePoolOccupancy {
        ReflectionProbePoolOccupancy {
            class: self.class,
            slots: self.slots.slot_count() as u32,
            resident: self.slots.resident() as u32,
            bound: self.bound,
        }
    }

    /// The sums pass's group and the pool's slot count, or `None` for a pool
    /// of no slot.
    pub(crate) fn sums_dispatch(&self) -> Option<(&wgpu::BindGroup, u32)> {
        self.sums_group
            .as_ref()
            .map(|group| (group, self.slots.slot_count() as u32))
    }

    /// The memory ledger's rows for this pool, read back from what it
    /// bound: the colour array with every mip, the distance array, the
    /// table, the sums and the map. A pool of no slot reports its dummies,
    /// which it still allocates.
    pub(super) fn residency_rows(&self) -> [ResidencyAllocation; 5] {
        let section = [SectionId::ReflectionProbes as u16];
        let state = ResidencyAllocationState::Data;
        let rows = ClassLabels::of(self.class).rows;
        [
            texture_row(rows.colour, &self.colour, &section, state),
            texture_row(rows.distance, &self.distance, &section, state),
            buffer_row(rows.table, &self.table, &section, false),
            buffer_row(rows.sums, &self.sums, &section, true),
            buffer_row(rows.map, &self.map, &section, true),
        ]
    }

    /// The colour array's width, height and layer count (tests).
    #[cfg(test)]
    pub(crate) fn array_size(&self) -> wgpu::Extent3d {
        self.colour.size()
    }

    /// The distance array's width, height and layer count (tests).
    #[cfg(test)]
    pub(crate) fn distance_size(&self) -> wgpu::Extent3d {
        self.distance.size()
    }

    /// The colour and distance arrays (tests).
    #[cfg(test)]
    pub(crate) fn arrays(&self) -> [&wgpu::Texture; 2] {
        [&self.colour, &self.distance]
    }

    /// The table, sums and map buffers (tests).
    #[cfg(test)]
    pub(crate) fn buffers(&self) -> [&GpuBuffer; 3] {
        [&self.table, &self.sums, &self.map]
    }
}

pub(crate) fn buffer_row(
    name: &'static str,
    buffer: &wgpu::Buffer,
    section_ids: &[u16],
    derived: bool,
) -> ResidencyAllocation {
    ResidencyAllocation {
        name,
        sources: sources(section_ids, derived),
        bytes: buffer.size(),
        state: ResidencyAllocationState::Data,
        shape: ResidencyAllocationShape::Buffer {
            binding_bytes: buffer.size(),
        },
    }
}

/// Tests also read buffers back and prefill them.
fn test_readable(usage: wgpu::BufferUsages) -> wgpu::BufferUsages {
    #[cfg(test)]
    let usage = usage | wgpu::BufferUsages::COPY_SRC;
    usage
}

fn dummy_array(
    device: &GpuDevice,
    queue: &dyn QueueWrites,
    label: &'static str,
    format: wgpu::TextureFormat,
) -> GpuTexture {
    let texel = format
        .block_copy_size(None)
        .expect("an uncompressed format") as usize;
    device.new_texture_with_data(
        queue,
        &array_descriptor(label, format, 1, 1, 1),
        wgpu::util::TextureDataOrder::LayerMajor,
        &vec![0u8; texel],
    )
}

fn array_view(texture: &wgpu::Texture, label: &'static str) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some(label),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// A pool array: `mip_levels` is the class's colour chain count (1 for the
/// distance tiles), `layers` the pool's layers.
fn array_descriptor(
    label: &'static str,
    format: wgpu::TextureFormat,
    dimension: u32,
    mip_levels: u32,
    layers: u32,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: dimension,
            height: dimension,
            depth_or_array_layers: layers,
        },
        mip_level_count: mip_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    }
}
