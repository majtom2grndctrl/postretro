// Fluid pass group 5, the scene inputs: scene depth, the eye fog weight, the
// mod's reflection style and the screen-space reflection target, built at full
// init and rebuilt only with the scene targets and the reflection target.
// See: context/lib/rendering_pipeline.md §7.3a, §10

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice};
use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;

/// Pipeline group of the fluid scene inputs.
pub(crate) const FLUID_SCENE_INPUTS_GROUP: u32 = 5;

/// Group 5 binding of the reflection target: the screen-space layer, or its
/// 1×1 placeholder.
pub(crate) const FLUID_REFLECTION_TARGET_BINDING: u32 = 2;

/// The fluid scene uniform (binding 1), the shader's `FluidSceneInputs`
/// member for member: the eye fog weight, the reflection style
/// (`FluidReflectionStyle::uniform_value`), and the reflection target's
/// extent over the scene's per axis, 0 while only its placeholder is bound.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct FluidSceneUniform {
    pub fog_weight: f32,
    pub reflection_style: u32,
    pub ssr_scale: [f32; 2],
}
pub(crate) const FLUID_SCENE_UNIFORM_BYTES: u64 = std::mem::size_of::<FluidSceneUniform>() as u64;

impl FluidSceneUniform {
    fn from_inputs(fog_weight: f32, style: FluidReflectionStyle, ssr_scale: [f32; 2]) -> Self {
        Self {
            fog_weight,
            reflection_style: style.uniform_value(),
            ssr_scale,
        }
    }
}

/// The eye fog weight before any write: a renderer built or recreated
/// mid-level draws fog on its first frame.
const DEFAULT_FLUID_FOG_WEIGHT: f32 = 1.0;

/// Scene depth, loaded under the pass's read-only depth attachment, the
/// scene uniform, and the reflection target, filtered through the shared
/// linear-clamp sampler in smooth style. Textures and a uniform, never
/// storage: the shared groups already spend the whole FRAGMENT storage budget.
pub(crate) fn fluid_scene_inputs_bind_group_layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
    [
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: NonZeroU64::new(FLUID_SCENE_UNIFORM_BYTES),
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: FLUID_REFLECTION_TARGET_BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
    ]
}

/// Group 5's layout, uniform and bind group. A level with no fluid, or none
/// yet, still has it current: only the scene-target rebuild and a reflection
/// target's creation, resize or release (a fluid install, a tier change or
/// unload) rebuild it.
pub(crate) struct FluidSceneInputs {
    layout: wgpu::BindGroupLayout,
    /// Written only when the fog weight, the reflection style or the target
    /// scale changes.
    uniform_buffer: GpuBuffer,
    bind_group: wgpu::BindGroup,
    /// Group 5 over the current scene depth and the reflection target's
    /// placeholder, rebuilt with the scene targets. Releasing a level's
    /// target rebinds this one, so a release creates no bind group.
    placeholder_bind_group: wgpu::BindGroup,
    fog_weight: f32,
    reflection_style: FluidReflectionStyle,
    ssr_scale: [f32; 2],
    /// The uniform as last written.
    uploaded: FluidSceneUniform,
    /// The scene depth the bind group was last built over, kept so a
    /// reflection target change rebinds the current one.
    scene_depth: wgpu::TextureView,
    /// The reflection target or placeholder the bind group was last built
    /// over; tests compare it with what the reflection pass holds.
    #[cfg(test)]
    reflection_target: wgpu::TextureView,
    /// Bind group builds so far, init included; tests read it.
    #[cfg(test)]
    builds: u32,
}

fn create_bind_group(
    device: &GpuDevice,
    layout: &wgpu::BindGroupLayout,
    scene_depth: &wgpu::TextureView,
    uniform_buffer: &wgpu::Buffer,
    reflection_target: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.new_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Fluid Surface Scene Inputs Bind Group (group 5)"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(scene_depth),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: FLUID_REFLECTION_TARGET_BINDING,
                resource: wgpu::BindingResource::TextureView(reflection_target),
            },
        ],
    })
}

/// Group 5's layout and uniform, cloned out of the fluid pass's live group
/// so a level build on any thread builds a set's own group 5 over its
/// reflection target: the group a publish lends to the pass as built.
#[derive(Clone)]
pub(crate) struct FluidSceneGroupLayout {
    layout: wgpu::BindGroupLayout,
    uniform_buffer: GpuBuffer,
}

impl FluidSceneGroupLayout {
    /// A set's live group over `scene_depth` and its `reflection_target`.
    pub(crate) fn build_live_group(
        &self,
        device: &GpuDevice,
        scene_depth: &wgpu::TextureView,
        reflection_target: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        create_bind_group(
            device,
            &self.layout,
            scene_depth,
            &self.uniform_buffer,
            reflection_target,
        )
    }
}

impl FluidSceneInputs {
    /// This group's layout and uniform, for a level build's own group 5.
    pub(crate) fn group_layout(&self) -> FluidSceneGroupLayout {
        FluidSceneGroupLayout {
            layout: self.layout.clone(),
            uniform_buffer: self.uniform_buffer.clone(),
        }
    }

    /// Build group 5 over the current scene depth and the reflection
    /// target's placeholder, at full init.
    pub fn new(
        device: &GpuDevice,
        scene_depth: &wgpu::TextureView,
        reflection_target: &wgpu::TextureView,
    ) -> Self {
        // Claimed here, not by the callers: the planar layer's group builds
        // on a resize or tier change with no family of its own open.
        let _claim = postretro_memory::family(postretro_memory::Family::Fluid);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Fluid Surface Scene Inputs BGL (group 5)"),
            entries: &fluid_scene_inputs_bind_group_layout_entries(),
        });
        // Pixel style until the mod's profile says otherwise: frame capture,
        // which loads no manifest, keeps it.
        let initial = FluidSceneUniform::from_inputs(
            DEFAULT_FLUID_FOG_WEIGHT,
            FluidReflectionStyle::default(),
            [0.0; 2],
        );
        let uniform_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Fluid Surface Scene Uniform"),
            contents: bytemuck::bytes_of(&initial),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let placeholder_bind_group = create_bind_group(
            device,
            &layout,
            scene_depth,
            &uniform_buffer,
            reflection_target,
        );
        Self {
            layout,
            uniform_buffer,
            bind_group: placeholder_bind_group.clone(),
            placeholder_bind_group,
            fog_weight: DEFAULT_FLUID_FOG_WEIGHT,
            reflection_style: FluidReflectionStyle::default(),
            ssr_scale: [0.0; 2],
            uploaded: initial,
            scene_depth: scene_depth.clone(),
            #[cfg(test)]
            reflection_target: reflection_target.clone(),
            #[cfg(test)]
            builds: 1,
        }
    }

    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    pub fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }

    /// Rebuild over `scene_depth` and `reflection_target`, the target or its
    /// placeholder. Only the scene-target rebuild and a reflection target's
    /// creation, resize or release call it: the frame never builds a bind
    /// group.
    pub fn rebuild(
        &mut self,
        device: &GpuDevice,
        scene_depth: &wgpu::TextureView,
        reflection_target: &wgpu::TextureView,
    ) {
        self.bind_group = create_bind_group(
            device,
            &self.layout,
            scene_depth,
            &self.uniform_buffer,
            reflection_target,
        );
        self.scene_depth = scene_depth.clone();
        #[cfg(test)]
        {
            self.reflection_target = reflection_target.clone();
            self.builds += 1;
        }
    }

    /// Rebuild over a recreated scene depth: the placeholder group always,
    /// and the live group over `reflection_target` when one exists, else
    /// the live group is the placeholder's.
    pub fn rebuild_scene(
        &mut self,
        device: &GpuDevice,
        scene_depth: &wgpu::TextureView,
        reflection_target: Option<&wgpu::TextureView>,
        placeholder: &wgpu::TextureView,
    ) {
        self.placeholder_bind_group = create_bind_group(
            device,
            &self.layout,
            scene_depth,
            &self.uniform_buffer,
            placeholder,
        );
        #[cfg(test)]
        {
            self.builds += 1;
        }
        match reflection_target {
            Some(target) => self.rebuild(device, scene_depth, target),
            None => {
                self.scene_depth = scene_depth.clone();
                self.bind_placeholder(placeholder);
            }
        }
    }

    /// The live group: over the reflection target while one is bound, else
    /// the placeholder's. A level set takes it with its target.
    pub fn live_bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }

    /// Bind a level set's live group, built over the current scene depth and
    /// `reflection_target`, with no bind group built.
    pub fn bind_live(&mut self, group: wgpu::BindGroup, reflection_target: &wgpu::TextureView) {
        self.bind_group = group;
        #[cfg(test)]
        {
            self.reflection_target = reflection_target.clone();
        }
        #[cfg(not(test))]
        let _ = reflection_target;
    }

    /// Bind the prebuilt placeholder group: a released reflection target's
    /// group drops with no bind group built.
    pub fn bind_placeholder(&mut self, placeholder: &wgpu::TextureView) {
        self.bind_group = self.placeholder_bind_group.clone();
        #[cfg(test)]
        {
            self.reflection_target = placeholder.clone();
        }
        #[cfg(not(test))]
        let _ = placeholder;
    }

    /// The scene depth group 5 is bound over.
    pub fn bound_scene_depth(&self) -> &wgpu::TextureView {
        &self.scene_depth
    }

    /// Store the frame's eye fog weight; it uploads before the next fluid pass.
    pub fn set_fog_weight(&mut self, weight: f32) {
        // Clamped so a stray value cannot push murk past the fog colour; a
        // NaN keeps the last weight rather than poisoning the uniform.
        if !weight.is_nan() {
            self.fog_weight = weight.clamp(0.0, 1.0);
        }
    }

    /// Store the mod's reflection style; it uploads before the next fluid
    /// pass. Change-driven: a commit that keeps the style writes nothing.
    pub fn set_reflection_style(&mut self, style: FluidReflectionStyle) {
        self.reflection_style = style;
    }

    /// Store the bound reflection target's scale; it uploads before the next
    /// fluid pass. Set with every target creation, resize and release.
    pub fn set_ssr_scale(&mut self, scale: [f32; 2]) {
        self.ssr_scale = scale;
    }

    /// The uniform as the next upload writes it.
    pub fn pending(&self) -> FluidSceneUniform {
        FluidSceneUniform::from_inputs(self.fog_weight, self.reflection_style, self.ssr_scale)
    }

    /// Write the uniform if the fog weight, the reflection style or the
    /// target scale changed since it last uploaded.
    pub fn upload(&mut self, queue: &crate::render::uploads::UploadQueue) {
        let uniform = self.pending();
        if uniform == self.uploaded {
            return;
        }
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        self.uploaded = uniform;
    }

    #[cfg(test)]
    pub fn fog_weight(&self) -> f32 {
        self.fog_weight
    }

    /// The uniform as last written; tests read it.
    #[cfg(test)]
    pub fn uploaded(&self) -> FluidSceneUniform {
        self.uploaded
    }

    /// The scene depth the bind group was last built over, and the build count.
    #[cfg(test)]
    pub fn scene_depth(&self) -> (&wgpu::TextureView, u32) {
        (&self.scene_depth, self.builds)
    }

    /// The reflection target or placeholder the bind group was last built
    /// over.
    #[cfg(test)]
    pub fn bound_reflection_target(&self) -> &wgpu::TextureView {
        &self.reflection_target
    }
}
