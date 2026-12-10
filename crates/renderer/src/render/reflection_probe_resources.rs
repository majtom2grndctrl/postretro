// One level's reflection probe records: a pool per class (slot-indexed
// colour and distance arrays, share table, sums and level-id → slot map),
// with the sums pass's groups over them, built at level install whatever
// surfaces read them.
// See: context/lib/rendering_pipeline.md §7.3a (Live lighting) · context/lib/resource_management.md §5.3

mod labels;
mod pool;

use crate::render::GpuDevice;
use crate::render::queue_writes::QueueWrites;
use std::num::NonZeroU64;

use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LOBE_COUNT, ReflectionProbeClass, ReflectionProbesSection,
};
use postretro_level_loader::ReflectionProbeStreamingMode;
use postretro_render_cpu::fluid_surface::prepared::ProbeArrayFormat;
use postretro_render_cpu::fluid_surface::reflection::{
    FLUID_PROBE_STRIDE, FLUID_PROBE_SUM_STRIDE, FLUID_PROBE_TABLE_HEADER_BYTES,
    probe_class_tiles_usable, usable_probe_section,
};
use postretro_render_cpu::reflection_probe_pool::{
    AllResidentPlan, ProbeInstallMode, all_resident_plan, class_ceiling,
};

use pool::PoolShape;
pub(crate) use pool::ProbePool;

use super::reflection_probe_residency::ReflectionProbeResidencyReport;

/// The sums pass's own group: the sums it writes, then the share table it
/// reads. One layout, one group per pool.
pub(crate) const PROBE_SUMS_PASS_SUMS_BINDING: u32 = 0;
pub(crate) const PROBE_SUMS_PASS_TABLE_BINDING: u32 = 1;

/// The sums pass's own group layout entries: the sums, its one writable
/// binding, and the share table it reads, both storage so one layout binds
/// either pool. IP rule (owner review to change, rendering_pipeline.md
/// §7.3a): the pass writes nothing but the sums.
pub(crate) fn probe_sums_pass_bind_group_layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    let storage = |binding, read_only, size: usize| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: NonZeroU64::new(size as u64),
        },
        count: None,
    };
    [
        storage(
            PROBE_SUMS_PASS_SUMS_BINDING,
            false,
            REFLECTION_PROBE_LOBE_COUNT * FLUID_PROBE_SUM_STRIDE,
        ),
        storage(
            PROBE_SUMS_PASS_TABLE_BINDING,
            true,
            FLUID_PROBE_TABLE_HEADER_BYTES + FLUID_PROBE_STRIDE,
        ),
    ]
}

/// The section a level installs probes from: one whose records and bindings
/// are readable and that binds some face, fluid or world. Anything else
/// allocates no probe resource.
pub(crate) fn level_probe_section(
    section: Option<&ReflectionProbesSection>,
) -> Option<&ReflectionProbesSection> {
    usable_probe_section(section)
        .filter(|section| !section.fluid_bindings.is_empty() || !section.world_bindings.is_empty())
}

/// What a level's probe build binds from the renderer: the sums pass's own
/// group layout, cloned for a level build on any thread.
#[derive(Clone)]
pub(crate) struct ReflectionProbeLevelLayout {
    pub(super) sums_layout: wgpu::BindGroupLayout,
}

impl ReflectionProbeLevelLayout {
    /// Build the level's pools and install its probes, all resident: `None`
    /// (no [`level_probe_section`]) allocates nothing. In this slice both
    /// modes install every probe of each class within its ceiling at level
    /// install; `mode` is recorded for the residency report. An install-time
    /// upload takes the raw queue, as the SH atlases do.
    pub(crate) fn build(
        &self,
        device: &GpuDevice,
        queue: &dyn QueueWrites,
        section: Option<&ReflectionProbesSection>,
        mode: ReflectionProbeStreamingMode,
    ) -> Option<ReflectionProbeResources> {
        let section = level_probe_section(section)?;
        let probes =
            ReflectionProbeResources::all_resident(device, queue, section, mode, &self.sums_layout);
        log::info!("{}", probes.residency_report().log_line());
        Some(probes)
    }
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

/// `class`'s all-resident plan over `section`, or an empty one, logged once,
/// when the pool cannot install the class's tiles. A class past its ceiling
/// warns once with its count.
fn class_plan(section: &ReflectionProbesSection, class: ReflectionProbeClass) -> AllResidentPlan {
    let holds_tiles = section.tile_count(class) > 0;
    if holds_tiles && !probe_class_tiles_usable(section, class) {
        log::warn!(
            "[Renderer] Reflection probes: the {class} tiles cannot install; {} {class} probe(s) \
             draw as unbound",
            section.tile_count(class)
        );
        return AllResidentPlan {
            slots: 0,
            installs: Vec::new(),
            past_ceiling: None,
        };
    }
    let plan = all_resident_plan(section, class);
    if let Some(count) = plan.past_ceiling {
        // Interim until probe streaming lands (reflection-probe-streaming,
        // Task 10): the pool holds the first `ceiling` probes of the class
        // in record order, and the rest draw as unbound.
        log::warn!(
            "[Renderer] Reflection probes: {count} {class} probes pass the {} {class} \
             ceiling; the first {} in record order are resident and the rest draw as unbound",
            class_ceiling(class),
            plan.slots,
        );
    }
    plan
}

/// One level's probe records: a pool per class, each with the sums pass's
/// group over its sums and table. The level set owns them, so they drop with
/// it at release; no pass or renderer-lifetime state holds the sums or a
/// group over them. Probe-term surfaces borrow them into their own groups:
/// fluid the water pool, the glossy overlay the world pool. A level with
/// fluid surfaces and no probes binds [`Self::dummies`], which the fluid
/// install owns.
pub(crate) struct ReflectionProbeResources {
    water: ProbePool,
    world: ProbePool,
    /// How the level's probes reside, `None` for the dummies.
    mode: Option<ReflectionProbeStreamingMode>,
}

impl ReflectionProbeResources {
    /// Every class's probes within its ceiling resident, installed in one
    /// pass of writes at build: each pool sized to its class's probes
    /// (`all_resident_pool_slots`), each probe's whole record written before
    /// its map entry. Settled installs: all-resident mode never fades.
    fn all_resident(
        device: &GpuDevice,
        queue: &dyn QueueWrites,
        section: &ReflectionProbesSection,
        mode: ReflectionProbeStreamingMode,
        sums_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let format = probe_array_format(section);
        let pool = |class| {
            let plan = class_plan(section, class);
            let mut pool = ProbePool::new(
                device,
                queue,
                PoolShape {
                    section: Some(section),
                    class,
                    slots: plan.slots,
                    format,
                },
                Some(sums_layout),
            );
            pool.reside(
                queue,
                section,
                &[],
                &plan.installs,
                ProbeInstallMode::Settled,
            );
            pool
        };
        let water = pool(ReflectionProbeClass::Water);
        let world = pool(ReflectionProbeClass::World);
        Self {
            water,
            world,
            mode: Some(mode),
        }
    }

    /// The dummies a fixed probe layout needs where the level has no probes:
    /// 1×1 one-layer zero arrays, free tables, zeroed sums and all-absent
    /// maps, with no sums group, so the sums pass never dispatches over them.
    /// No fragment reads any of them, since every probe index is then the
    /// no-probe value and every map entry non-resident.
    pub(crate) fn dummies(device: &GpuDevice, queue: &dyn QueueWrites) -> Self {
        let dummy = |class| {
            ProbePool::new(
                device,
                queue,
                PoolShape {
                    section: None,
                    class,
                    slots: 0,
                    format: None,
                },
                None,
            )
        };
        Self {
            water: dummy(ReflectionProbeClass::Water),
            world: dummy(ReflectionProbeClass::World),
            mode: None,
        }
    }

    /// `class`'s pool.
    pub(crate) fn class(&self, class: ReflectionProbeClass) -> &ProbePool {
        match class {
            ReflectionProbeClass::Water => &self.water,
            ReflectionProbeClass::World => &self.world,
        }
    }

    /// Evict and install probes of `class`'s pool: the install/evict seam
    /// probe streaming's drain will drive (reflection-probe-streaming, Task
    /// 9); tests drive it until then. `section` holds the records and tiles;
    /// `mode` is the installs' fade start: `Play` from the drain in play,
    /// `Settled` while settling.
    #[cfg(test)]
    pub(crate) fn reside(
        &mut self,
        queue: &dyn QueueWrites,
        section: &ReflectionProbesSection,
        class: ReflectionProbeClass,
        evict: &[u32],
        install: &[u32],
        mode: ProbeInstallMode,
    ) -> postretro_render_cpu::reflection_probe_pool::ProbePoolBatch {
        match class {
            ReflectionProbeClass::Water => &mut self.water,
            ReflectionProbeClass::World => &mut self.world,
        }
        .reside(queue, section, evict, install, mode)
    }

    /// The sums pass's dispatches: each pool with a slot, its group and its
    /// slot count. Its work follows the pools, never the level's probe count.
    pub(crate) fn sums_dispatches(&self) -> impl Iterator<Item = (&wgpu::BindGroup, u32)> {
        [&self.water, &self.world]
            .into_iter()
            .filter_map(ProbePool::sums_dispatch)
    }

    /// The memory ledger's probe rows: per class (water, then world-face)
    /// its colour array with every mip, distance array, share table, sums
    /// and slot map, read back from what is bound.
    pub(crate) fn residency_report(&self) -> ReflectionProbeResidencyReport {
        let rows = [&self.water, &self.world]
            .into_iter()
            .flat_map(ProbePool::residency_rows)
            .collect();
        ReflectionProbeResidencyReport::new(rows, self.mode)
    }

    /// The water pool's sums, for readback and prefill (tests).
    #[cfg(test)]
    pub(crate) fn sums_buffer(&self) -> &crate::render::GpuBuffer {
        self.water.buffers()[1]
    }
}

#[cfg(test)]
#[path = "reflection_probe_resources_tests.rs"]
mod tests;
