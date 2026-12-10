// One level's reflection probe records: each class's colour and distance
// arrays and share table, and the live-lighting sums, with the sums pass's
// group over them, built at level install whatever surfaces read them.
// See: context/lib/rendering_pipeline.md §7.3a (Live lighting) · context/lib/resource_management.md §5.3

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};
use std::num::NonZeroU64;

use postretro_level_format::SectionId;
use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_render_cpu::fluid_surface::prepared::ProbeArrayFormat;
pub(crate) use postretro_render_cpu::fluid_surface::prepared::installable_probe_section;
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_SUMS_BYTES, FLUID_PROBE_TABLE_BYTES, pack_probe_table,
};

use super::reflection_probe_residency::{
    REFLECTION_PROBE_COLOUR, REFLECTION_PROBE_DISTANCE, REFLECTION_PROBE_SHARE_TABLE,
    REFLECTION_PROBE_SUMS, REFLECTION_PROBE_WORLD_COLOUR, REFLECTION_PROBE_WORLD_DISTANCE,
    REFLECTION_PROBE_WORLD_SHARE_TABLE, ReflectionProbeResidencyReport,
};
use super::residency::{
    ResidencyAllocation, ResidencyAllocationShape, ResidencyAllocationState, sources, texture_row,
};

/// The sums pass's own group: the sums it writes, then the share table it
/// reads.
pub(crate) const PROBE_SUMS_PASS_SUMS_BINDING: u32 = 0;
pub(crate) const PROBE_SUMS_PASS_TABLE_BINDING: u32 = 1;

/// The sums pass's own group layout entries: the sums, its one writable
/// binding, and the share table it reads. IP rule (owner review to change,
/// rendering_pipeline.md §7.3a): the pass writes nothing but the sums.
pub(crate) fn probe_sums_pass_bind_group_layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    [
        wgpu::BindGroupLayoutEntry {
            binding: PROBE_SUMS_PASS_SUMS_BINDING,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: false },
                has_dynamic_offset: false,
                min_binding_size: NonZeroU64::new(FLUID_PROBE_SUMS_BYTES as u64),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: PROBE_SUMS_PASS_TABLE_BINDING,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: NonZeroU64::new(FLUID_PROBE_TABLE_BYTES as u64),
            },
            count: None,
        },
    ]
}

/// The section a level installs probes from: an installable one that binds
/// some face, fluid or world. Anything else allocates no probe resource.
pub(crate) fn level_probe_section(
    section: Option<&ReflectionProbesSection>,
) -> Option<&ReflectionProbesSection> {
    installable_probe_section(section)
        .filter(|section| !section.fluid_bindings.is_empty() || !section.world_bindings.is_empty())
}

/// What a level's probe build binds from the renderer: the sums pass's own
/// group layout, cloned for a level build on any thread.
#[derive(Clone)]
pub(crate) struct ReflectionProbeLevelLayout {
    pub(super) sums_layout: wgpu::BindGroupLayout,
}

impl ReflectionProbeLevelLayout {
    /// Upload the level's probes: `None` (no [`level_probe_section`])
    /// allocates nothing. An install-time upload takes the raw queue, as
    /// the SH atlases do.
    pub(crate) fn build(
        &self,
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        section: Option<&ReflectionProbesSection>,
    ) -> Option<ReflectionProbeResources> {
        let section = level_probe_section(section)?;
        let probes = ReflectionProbeResources::new(device, queue, section, &self.sums_layout);
        log::info!("{}", probes.residency_report().log_line());
        Some(probes)
    }
}

/// The sums buffer's usage: written by the sums pass as storage, read by
/// probe-term fragments as a uniform; one buffer, so no copy sits between
/// them. Tests also read it back and prefill it.
fn sums_usage() -> wgpu::BufferUsages {
    let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::UNIFORM;
    #[cfg(test)]
    let usage = usage | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
    usage
}

/// BC6H tiles stay compressed through upload, as the SH atlases do: the
/// device requires `TEXTURE_COMPRESSION_BC` at init (see
/// `renderer_init_resources.rs`), so no adapter reaches here without it. The
/// uncompressed debug tag uploads as `Rgba16Float` through the same binding.
fn probe_array_format(section: &ReflectionProbesSection) -> Option<wgpu::TextureFormat> {
    postretro_render_cpu::fluid_surface::prepared::probe_array_format(section).map(|format| {
        match format {
            ProbeArrayFormat::Bc6hRgbUfloat => wgpu::TextureFormat::Bc6hRgbUfloat,
            ProbeArrayFormat::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
        }
    })
}

/// One class's colour and distance arrays and share table: the water class
/// (fluid group 4, the fluid reflection pass) or the world-face class (the
/// glossy overlay). A class holding no tile binds 1×1 one-layer zero arrays,
/// which no face samples, since no face of that class binds a probe.
pub(crate) struct ProbeClassResources {
    colour: GpuTexture,
    colour_view: wgpu::TextureView,
    distance: GpuTexture,
    distance_view: wgpu::TextureView,
    /// The class's share table: a uniform at the level cap, indexed by level
    /// probe id, each row's layer the probe's tile in this class. `COPY_DST`
    /// so a slot's row can be written on its install.
    table: GpuBuffer,
}

impl ProbeClassResources {
    /// `class`'s arrays and table from `section` (already a
    /// [`level_probe_section`]), or the dummies with no section, or for a
    /// class holding no tile.
    fn upload(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        section: Option<&ReflectionProbesSection>,
        class: ReflectionProbeClass,
    ) -> Self {
        let labels = ClassLabels::of(class);
        let tiles = section.and_then(|section| {
            let count = section.tile_count(class) as u32;
            let format = probe_array_format(section)?;
            (count > 0).then(|| (section.class_tiles(class), format, count))
        });
        let (colour, distance) = match tiles {
            Some((tiles, format, count)) => (
                // A class's tiles sit in index order, each tile's mips in
                // sequence: `LayerMajor` order, one tile per layer.
                device.new_texture_with_data(
                    queue,
                    &array_descriptor(
                        labels.colour,
                        format,
                        tiles.tile_dimension,
                        tiles.colour_mip_count,
                        count,
                    ),
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &tiles.colour,
                ),
                // Uploaded as stored (little-endian f16); 0 is no surface.
                device.new_texture_with_data(
                    queue,
                    &array_descriptor(
                        labels.distance,
                        wgpu::TextureFormat::R16Float,
                        tiles.tile_dimension,
                        1,
                        count,
                    ),
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &tiles.distances,
                ),
            ),
            None => (
                device.new_texture_with_data(
                    queue,
                    &array_descriptor(
                        labels.colour_dummy,
                        wgpu::TextureFormat::Rgba16Float,
                        1,
                        1,
                        1,
                    ),
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &[0u8; 8],
                ),
                device.new_texture_with_data(
                    queue,
                    &array_descriptor(
                        labels.distance_dummy,
                        wgpu::TextureFormat::R16Float,
                        1,
                        1,
                        1,
                    ),
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &[0u8; 2],
                ),
            ),
        };
        let colour_view = colour.create_view(&wgpu::TextureViewDescriptor {
            label: Some(labels.colour),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let distance_view = distance.create_view(&wgpu::TextureViewDescriptor {
            label: Some(labels.distance),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let table = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(labels.table),
            contents: &pack_probe_table(section, class),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            colour,
            colour_view,
            distance,
            distance_view,
            table,
        }
    }

    /// The colour array, one tile per layer with the class's mip chain.
    pub(crate) fn colour_view(&self) -> &wgpu::TextureView {
        &self.colour_view
    }

    /// The share table, a uniform at the cap.
    pub(crate) fn table_binding(&self) -> wgpu::BindingResource<'_> {
        self.table.as_entire_binding()
    }

    /// The distance array, in the colour array's layers.
    pub(crate) fn distance_view(&self) -> &wgpu::TextureView {
        &self.distance_view
    }

    /// The colour array's tile width, height and layer count.
    #[cfg(test)]
    pub(crate) fn array_size(&self) -> wgpu::Extent3d {
        self.colour.size()
    }

    /// The distance array's tile width, height and layer count.
    #[cfg(test)]
    pub(crate) fn distance_size(&self) -> wgpu::Extent3d {
        self.distance.size()
    }

    /// The colour and distance arrays themselves, for their usage and mip
    /// count (tests).
    #[cfg(test)]
    pub(crate) fn arrays(&self) -> [&wgpu::Texture; 2] {
        [&self.colour, &self.distance]
    }

    /// The share table buffer, for its usage (tests).
    #[cfg(test)]
    pub(crate) fn table(&self) -> &GpuBuffer {
        &self.table
    }
}

/// A class's GPU labels and memory-ledger row names.
struct ClassLabels {
    colour: &'static str,
    distance: &'static str,
    colour_dummy: &'static str,
    distance_dummy: &'static str,
    table: &'static str,
    rows: [&'static str; 3],
}

impl ClassLabels {
    fn of(class: ReflectionProbeClass) -> Self {
        match class {
            ReflectionProbeClass::Water => Self {
                colour: "Reflection Probe Water Array",
                distance: "Reflection Probe Water Distance Array",
                colour_dummy: "Reflection Probe Water Array Dummy",
                distance_dummy: "Reflection Probe Water Distance Array Dummy",
                table: "Reflection Probe Water Table",
                rows: [
                    REFLECTION_PROBE_COLOUR,
                    REFLECTION_PROBE_DISTANCE,
                    REFLECTION_PROBE_SHARE_TABLE,
                ],
            },
            ReflectionProbeClass::World => Self {
                colour: "Reflection Probe World Array",
                distance: "Reflection Probe World Distance Array",
                colour_dummy: "Reflection Probe World Array Dummy",
                distance_dummy: "Reflection Probe World Distance Array Dummy",
                table: "Reflection Probe World Table",
                rows: [
                    REFLECTION_PROBE_WORLD_COLOUR,
                    REFLECTION_PROBE_WORLD_DISTANCE,
                    REFLECTION_PROBE_WORLD_SHARE_TABLE,
                ],
            },
        }
    }
}

/// One level's probe records: each class's arrays and share table, and the
/// live-lighting sums, with the sums pass's group over them. The level set
/// owns them, so they drop with it at release; no pass or renderer-lifetime
/// state holds the sums or a group over them. Probe-term surfaces borrow
/// them into their own groups: fluid the water class, the glossy overlay the
/// world-face class, both the one sums buffer. A level with fluid surfaces
/// and no probes binds [`Self::dummies`], which the fluid install owns.
pub(crate) struct ReflectionProbeResources {
    water: ProbeClassResources,
    world: ProbeClassResources,
    /// One RGB sum per lobe per probe at the cap, indexed by level probe id,
    /// rewritten by the sums pass on every frame with a probe-term draw and
    /// read by both classes' readers. Never a table or a tile.
    sums: GpuBuffer,
    /// The installed probes the sums pass evaluates; 0 for the dummies.
    probe_count: u32,
    /// The sums pass's group 2, over `sums` and the water table, whose
    /// lights every probe's row carries alike in both tables; `None` for the
    /// dummies, which never dispatch.
    sums_bind_group: Option<wgpu::BindGroup>,
}

impl ReflectionProbeResources {
    /// Upload `section` (already a [`level_probe_section`]). Only
    /// [`ReflectionProbeLevelLayout::build`] calls this.
    fn new(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        section: &ReflectionProbesSection,
        sums_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        Self::create(device, queue, Some(section), Some(sums_layout))
    }

    /// The dummies a fixed probe layout needs where the level has no probes:
    /// 1×1 one-layer zero arrays, zeroed tables and zeroed sums, with no
    /// sums group, so the sums pass never dispatches over them. No fragment
    /// reads any of them, since every probe index is then the no-probe value.
    pub(crate) fn dummies(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
    ) -> Self {
        Self::create(device, queue, None, None)
    }

    fn create(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        section: Option<&ReflectionProbesSection>,
        sums_layout: Option<&wgpu::BindGroupLayout>,
    ) -> Self {
        // Both tables pack this same section, so each array's layers, the
        // tables' probe count (the sums shader's bound) and the dispatch's
        // probe count share one source.
        let water =
            ProbeClassResources::upload(device, queue, section, ReflectionProbeClass::Water);
        let world =
            ProbeClassResources::upload(device, queue, section, ReflectionProbeClass::World);
        if let Some(section) = section {
            log::info!(
                "[Renderer] Reflection probes installed: {} probes; {} water tile(s) at {}² × {} \
                 mip(s) ({} B colour, {} B distance), {} world tile(s) at {}² × {} mip(s) ({} B \
                 colour, {} B distance); {} fluid and {} world bound faces, share tables 2 × {} B",
                section.probes.len(),
                section.tile_count(ReflectionProbeClass::Water),
                section.water.tile_dimension,
                section.water.colour_mip_count,
                section.water.colour.len(),
                section.water.distances.len(),
                section.tile_count(ReflectionProbeClass::World),
                section.world.tile_dimension,
                section.world.colour_mip_count,
                section.world.colour.len(),
                section.world.distances.len(),
                section.fluid_bindings.len(),
                section.world_bindings.len(),
                FLUID_PROBE_TABLE_BYTES,
            );
        }
        // Zeroed at creation; the sums pass writes every installed probe's
        // sums before any fragment reads them.
        let sums = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Reflection Probe Sums"),
            size: FLUID_PROBE_SUMS_BYTES as u64,
            usage: sums_usage(),
            mapped_at_creation: false,
        });
        let probe_count = section.map_or(0, |section| section.probes.len() as u32);
        let sums_bind_group = sums_layout.filter(|_| probe_count > 0).map(|sums_layout| {
            device.new_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Reflection Probe Sums Pass Bind Group"),
                layout: sums_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: PROBE_SUMS_PASS_SUMS_BINDING,
                        resource: sums.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: PROBE_SUMS_PASS_TABLE_BINDING,
                        resource: water.table.as_entire_binding(),
                    },
                ],
            })
        });
        Self {
            water,
            world,
            sums,
            probe_count,
            sums_bind_group,
        }
    }

    /// The sums pass's group and the probes it evaluates, or `None` for the
    /// dummies.
    pub(crate) fn sums_dispatch(&self) -> Option<(&wgpu::BindGroup, u32)> {
        self.sums_bind_group
            .as_ref()
            .map(|group| (group, self.probe_count))
    }

    /// `class`'s arrays and table.
    pub(crate) fn class(&self, class: ReflectionProbeClass) -> &ProbeClassResources {
        match class {
            ReflectionProbeClass::Water => &self.water,
            ReflectionProbeClass::World => &self.world,
        }
    }

    /// The live-lighting sums, read as a uniform by probe-term fragments.
    pub(crate) fn sums_binding(&self) -> wgpu::BindingResource<'_> {
        self.sums.as_entire_binding()
    }

    /// The memory ledger's probe rows: each class's colour array with every
    /// mip, its distance array and its share table, then the sums, read back
    /// from what is bound. A class holding no tile reports its 1×1 dummies
    /// and its table, which it still allocates.
    pub(crate) fn residency_report(&self) -> ReflectionProbeResidencyReport {
        let section = [SectionId::ReflectionProbes as u16];
        let state = ResidencyAllocationState::Data;
        let mut rows = Vec::with_capacity(7);
        for class in ReflectionProbeClass::ALL {
            let [colour, distance, table] = ClassLabels::of(class).rows;
            let resources = self.class(class);
            rows.push(texture_row(colour, &resources.colour, &section, state));
            rows.push(texture_row(distance, &resources.distance, &section, state));
            rows.push(buffer_row(table, &resources.table, &section, false));
        }
        rows.push(buffer_row(
            REFLECTION_PROBE_SUMS,
            &self.sums,
            &section,
            true,
        ));
        ReflectionProbeResidencyReport::new(rows)
    }

    /// The sums buffer, for readback and prefill (tests).
    #[cfg(test)]
    pub(crate) fn sums_buffer(&self) -> &GpuBuffer {
        &self.sums
    }
}

fn buffer_row(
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

/// `mip_levels` is the class's colour chain count (id 54 stores each tile's
/// mips in sequence, which is `LayerMajor` order), 1 for the distance tiles.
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

#[cfg(test)]
#[path = "reflection_probe_resources_tests.rs"]
mod tests;
