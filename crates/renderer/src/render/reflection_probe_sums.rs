// The live-lighting sums pass: once per frame with a probe-term draw, a
// compute dispatch over each probe pool's slots writes every resident slot's
// per-lobe light sums, which probe-term fragments blend.
// See: context/lib/rendering_pipeline.md §7.3a (Live lighting), §10

use crate::render::GpuDevice;
use postretro_render_cpu::fluid_surface::reflection::reflection_probe_sums_workgroups;

use crate::render::frame_timing::FrameTiming;
use crate::render::gpu_create::GpuCreate;
use crate::render::pipeline_layout::TIMING_PAIR_FLUID_REFLECTION_SUMS;
use crate::render::reflection_probe_resources::{
    ReflectionProbeLevelLayout, ReflectionProbeResources, probe_sums_pass_bind_group_layout_entries,
};

/// The sums shader: its own bindings and entry, then the light helpers it
/// shares with the fluid shader, then the curve helpers they read.
const SUMS_SHADER_SOURCE: &str = concat!(
    include_str!("../shaders/fluid_reflection_sums.wgsl"),
    "\n",
    include_str!("../shaders/reflection_probe_lobes.wgsl"),
    "\n",
    include_str!("../shaders/fluid_reflection_lights.wgsl"),
    "\n",
    include_str!("../shaders/curve_eval.wgsl"),
    "\n",
);

/// The sums pass's groups: 0 the shared camera group (the frame's animation
/// clock), 1 the level's SH group (the descriptors and curve samples script
/// writes land in), 2 its own (the sums and the share table).
pub(crate) const PROBE_SUMS_CAMERA_GROUP: u32 = 0;
pub(crate) const PROBE_SUMS_SH_GROUP: u32 = 1;
pub(crate) const PROBE_SUMS_OWN_GROUP: u32 = 2;
#[cfg(test)]
pub(crate) const PROBE_SUMS_BIND_GROUP_COUNT: usize = 3;

/// Every BGL entry set the sums pipeline layout composes, in group order.
/// GPU-free, so the budget tests derive the compute stage's inventory from
/// the builders the layout is created from.
#[cfg(test)]
pub(crate) fn probe_sums_pipeline_bind_group_layout_entries()
-> [Vec<wgpu::BindGroupLayoutEntry>; PROBE_SUMS_BIND_GROUP_COUNT] {
    [
        crate::render::pipeline_layout::uniform_bind_group_layout_entries().to_vec(),
        crate::render::sh_volume::sh_bind_group_layout_entries(),
        probe_sums_pass_bind_group_layout_entries().to_vec(),
    ]
}

/// The sums pass's pipeline and its own group's layout, built at full init.
/// It holds no sums and no group over them: those belong to the level.
pub(crate) struct ReflectionProbeSumsPass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    /// Dispatches recorded so far; tests read it.
    #[cfg(test)]
    dispatches: std::cell::Cell<u32>,
    /// Slots the dispatches recorded so far covered; tests read it.
    #[cfg(test)]
    dispatched_slots: std::cell::Cell<u64>,
}

impl ReflectionProbeSumsPass {
    pub(crate) fn new(
        device: &GpuDevice,
        camera_bgl: &wgpu::BindGroupLayout,
        sh_bgl: &wgpu::BindGroupLayout,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Reflection Probe Sums BGL"),
            entries: &probe_sums_pass_bind_group_layout_entries(),
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Reflection Probe Sums Shader"),
            source: wgpu::ShaderSource::Wgsl(SUMS_SHADER_SOURCE.into()),
        });
        // Same group order as `probe_sums_pipeline_bind_group_layout_entries`.
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Reflection Probe Sums Pipeline Layout"),
            bind_group_layouts: &[Some(camera_bgl), Some(sh_bgl), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.new_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Reflection Probe Sums Pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("fluid_reflection_sums_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pipeline,
            layout,
            #[cfg(test)]
            dispatches: std::cell::Cell::new(0),
            #[cfg(test)]
            dispatched_slots: std::cell::Cell::new(0),
        }
    }

    /// What a level's probe build binds: the pass's own group layout, for
    /// the level's group over its sums and share table.
    pub(crate) fn level_layout(&self) -> ReflectionProbeLevelLayout {
        ReflectionProbeLevelLayout {
            sums_layout: self.layout.clone(),
        }
    }

    /// Record one compute pass over `probes`' pools, one dispatch per pool
    /// with a slot, covering every resident slot of both, into the frame's
    /// encoder, timed inside the frame's prefilled query set. Its work
    /// follows the pools' slot counts, never the level's probe count. IP rule
    /// (owner review to change, rendering_pipeline.md §7.3a): every resident
    /// slot on every dispatching frame, none amortised. `camera` and `sh` are
    /// the frame's group-0 and level SH groups, the ones probe-term passes
    /// bind.
    pub(crate) fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timing: Option<&FrameTiming>,
        camera: &wgpu::BindGroup,
        sh: &wgpu::BindGroup,
        probes: &ReflectionProbeResources,
    ) {
        if probes.sums_dispatches().next().is_none() {
            return;
        }
        #[cfg(test)]
        self.dispatches.set(self.dispatches.get() + 1);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Reflection Probe Sums Pass"),
            timestamp_writes: timing
                .map(|timing| timing.compute_pass_writes(TIMING_PAIR_FLUID_REFLECTION_SUMS)),
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(PROBE_SUMS_CAMERA_GROUP, camera, &[]);
        pass.set_bind_group(PROBE_SUMS_SH_GROUP, sh, &[]);
        for (sums, slot_count) in probes.sums_dispatches() {
            #[cfg(test)]
            self.dispatched_slots
                .set(self.dispatched_slots.get() + u64::from(slot_count));
            pass.set_bind_group(PROBE_SUMS_OWN_GROUP, sums, &[]);
            pass.dispatch_workgroups(reflection_probe_sums_workgroups(slot_count), 1, 1);
        }
    }

    /// Dispatches recorded so far (tests).
    #[cfg(test)]
    pub(crate) fn dispatches(&self) -> u32 {
        self.dispatches.get()
    }

    /// Slots the dispatches recorded so far covered (tests).
    #[cfg(test)]
    pub(crate) fn dispatched_slots(&self) -> u64 {
        self.dispatched_slots.get()
    }
}

#[cfg(test)]
pub(crate) fn composed_sums_shader_source() -> &'static str {
    SUMS_SHADER_SOURCE
}
