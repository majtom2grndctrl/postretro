// UI render pass: hand-rolled instanced quad / 9-slice pipeline for panels and
// images. One instance per panel/image carries (rect, UV rect, color, 9-slice
// margin, painter depth); the vertex stage expands each instance into 9 regions.
// All wgpu lives here per renderer-owns-GPU. Text and its shadows have their
// own pipelines, owned by the `text` submodule and recorded into this same pass
// at their paint-stream position, with matching painter depths.
// See: context/lib/ui.md §5

use crate::render::gpu_create::GpuCreate;
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice, GpuTexture};

use bytemuck::{Pod, Zeroable};

use postretro_scripting_core::data_descriptors::PresentationTemplate;
use postretro_ui::UiTexture;
use postretro_ui::text::FontSystem;

pub(crate) use self::text::TextPrepareStats;
use self::text::{TextSpan, UiTextRenderer};

/// The text half of the pass: glyphon's letter atlas, the retained per-span
/// renderers with their change-gated prepare, and the shadows. Text spans
/// record into this same render pass at their retained paint-stream positions.
pub(crate) mod text;

mod composition;
mod focus_ring;
mod image_registry;
mod pipelines;
mod retained_layers;
mod text_shadow;

pub(crate) use composition::UiComposition;
use composition::*;
pub(crate) use focus_ring::{focus_ring_clip, push_focus_ring};
pub(crate) use image_registry::UiImageRegistry;
use retained_layers::{PresentationLayout, RetainedGameplayTree};

pub(crate) use postretro_ui::{
    UiDrawList, UiInstance, UiReadSnapshot, UiRingInstance, UiText, UiUniform, descriptor, layout,
    theme, tree,
};

#[cfg(test)]
mod border_gpu_test;
#[cfg(test)]
mod font_weight_fixture_test;
/// Headless regression for the multi-batch instance-buffer clobber: encodes two
/// non-empty batches into disjoint screen regions and asserts each region keeps
/// its own batch's color. Self-skips when no GPU adapter is present.
#[cfg(test)]
mod multi_batch_test;

/// Headless safety net for the multi-LAYER text compositing path: renders two
/// stacked retained-tree layers (distinct text per layer at disjoint positions)
/// into one offscreen target through a SINGLE `UiComposition` encode and asserts
/// each layer keeps its own text. Proves the historical per-layer encode loop
/// (two glyphon `prepare`s on the shared vertex buffer) clobbered the lower
/// layer — coverage `cargo test` otherwise can't see. Self-skips with no GPU
/// adapter.
#[cfg(test)]
mod multi_layer_text_golden_test;

#[cfg(test)]
mod ring_composition_test;

/// Headless GPU proof for `AnchoredTree.background`: a striped image drawn
/// full-backbuffer with cover fit at a 4:3 target, corners and outer bands
/// included, beneath a widget. Self-skips with no GPU adapter.
#[cfg(test)]
mod tree_background_gpu_test;

#[cfg(test)]
mod text_prepare_gate_test;

/// Builders and pixel comparisons the UI text tests and measurements share.
#[cfg(test)]
mod text_test_fixtures;

/// Large text on whole pixels: what it stores and where its letters land.
#[cfg(test)]
mod snapped_text_test;

/// Words layout and drawing share, and when they are forgotten.
#[cfg(test)]
mod text_run_cache_test;

/// Shadow cost measurements at 4K: the checkpoint, the finished screens and
/// the stages. Ignored by default.
#[cfg(test)]
mod text_shadow_checkpoint;
#[cfg(test)]
mod text_shadow_limit_checkpoint;
/// Headless pixels and counters for text shadows.
#[cfg(test)]
mod text_shadow_test;

const UI_QUAD_WGSL: &str = include_str!("../../shaders/ui_quad.wgsl");
const UI_RING_WGSL: &str = include_str!("../../shaders/ui_ring.wgsl");

/// 9 regions * 2 triangles * 3 vertices. The vertex shader keys off
/// `vertex_index` to expand one instance into the 9-slice geometry; total is
/// 9 regions × `VERTS_PER_REGION` (= 6u) in `ui_quad.wgsl` = 54.
const VERTS_PER_INSTANCE: u32 = 54;
/// One bounding quad (two triangles) per SDF ring instance.
const RING_VERTS_PER_INSTANCE: u32 = 6;

/// Initial instance-buffer capacity (records). Grows on demand in `encode`.
const INITIAL_INSTANCE_CAPACITY: usize = 64;
const INSTANCE_SIZE: usize = std::mem::size_of::<GpuUiInstance>();
const RING_INSTANCE_SIZE: usize = std::mem::size_of::<GpuUiRingInstance>();
const UI_DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;

/// Renderer-local instance layout. CPU UI draw lists stay GPU-free and carry no
/// painter depth; composition assigns depth as it uploads each batch.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuUiInstance {
    rect: [f32; 4],
    uv_rect: [f32; 4],
    color: [f32; 4],
    margin: [f32; 4],
    uv_margin: [f32; 4],
    depth: f32,
    draw_center: u32,
}

impl GpuUiInstance {
    fn from_ui(instance: &UiInstance, depth: f32) -> Self {
        Self {
            rect: instance.rect,
            uv_rect: instance.uv_rect,
            color: instance.color,
            margin: instance.margin,
            uv_margin: instance.uv_margin,
            depth,
            draw_center: instance.draw_center,
        }
    }
}

/// Renderer-local upload mirror for [`UiRingInstance`]. CPU records retain their
/// 48-byte shape-only ABI; this mirror appends the renderer-owned painter depth.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuUiRingInstance {
    rect: [f32; 4],
    color: [f32; 4],
    radius: f32,
    thickness: f32,
    start_angle: f32,
    sweep: f32,
    depth: f32,
}

impl GpuUiRingInstance {
    fn from_ui(instance: &UiRingInstance, depth: f32) -> Self {
        Self {
            rect: instance.rect,
            color: instance.color,
            radius: instance.radius,
            thickness: instance.thickness,
            start_angle: instance.start_angle,
            sweep: instance.sweep,
            depth,
        }
    }
}

/// GPU timestamps an encode writes. `shadow_masks` goes unwritten on a frame
/// that builds no mask, since no pass runs to write it.
#[derive(Default)]
pub(crate) struct UiPassTimestamps<'a> {
    pub(crate) shadow_masks: Option<wgpu::RenderPassTimestampWrites<'a>>,
    pub(crate) ui: Option<wgpu::RenderPassTimestampWrites<'a>>,
}

/// Instanced quad / 9-slice pass for panels and images. Owns its pipeline, BGL,
/// sampler, uniform buffer, instance buffer, and a 1×1 white texture so solid
/// panels and textured images share one instanced path. Uses a private UI depth
/// target so glyphon's text draw can share the pass while opaque upper-layer
/// quads still hard-occlude lower-layer text.
pub(crate) struct UiPass {
    opaque_pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    ring_pipeline: wgpu::RenderPipeline,
    uniform_buffer: GpuBuffer,
    instance_buffer: GpuBuffer,
    instance_capacity: usize,
    ring_instance_buffer: GpuBuffer,
    ring_instance_capacity: usize,
    ring_bind_group: wgpu::BindGroup,
    /// 1×1 white texel bound for solid panels (degenerate UV slice). An
    /// untextured panel and a textured image then share one instanced batch.
    /// Held so its ledger row lives as long as `white_bind_group`, which
    /// binds a view of it.
    _white: GpuTexture,
    /// Bind group for the white-texel batch (panels). Rebuilt only if the
    /// uniform buffer changes, which it never does after construction.
    white_bind_group: wgpu::BindGroup,
    /// The quad pipeline's bind-group layout and sampler, kept so an `image`
    /// widget asset uploaded later binds the same way the white texel does.
    image_bind_group_layout: wgpu::BindGroupLayout,
    image_sampler: wgpu::Sampler,

    /// The text half of the pass. Owns the letters' and shadows' pipelines and
    /// atlases, and the per-span draw recorders. See `text`.
    text: UiTextRenderer,

    /// Private depth target for the UI pass. It is cleared every encode and only
    /// exists to preserve painter depth across mixed UI commands.
    depth_texture: Option<GpuTexture>,
    depth_view: Option<wgpu::TextureView>,
    depth_size: [u32; 2],

    /// Per-stack-layer retained gameplay trees, held across frames so each
    /// layer's dirty-gate and bound-value diff pay off (a fresh tree is always
    /// dirty). One entry per modal-stack layer, indexed bottom→top to match the
    /// snapshot's `trees`; empty until the first gameplay frame installs a layer.
    /// The boot splash deliberately does NOT use this; it renders through
    /// `BootSplashPass`, outside gameplay UI and the retained tree stack.
    gameplay_trees: Vec<RetainedGameplayTree>,

    /// Per-live-instance layout state for passive world presentations. This is
    /// intentionally separate from `gameplay_trees`: it retains only taffy
    /// measurement/tween state, never a modal tree, focus list, or input state.
    presentation_layouts: std::collections::HashMap<u64, PresentationLayout>,
    /// Reusable translated aggregate swapped into the frame's layer list and
    /// returned after the single composition encode.
    presentation_draw: tree::UiDrawData,
    /// Monotonic mark used to prune layouts absent from the current input set
    /// without allocating a second set of active instance ids each frame.
    presentation_layout_generation: u64,
    /// Registered manifest data keyed by its stable handle. This is intentionally
    /// a renderer-side layout registry, not a UI tree/modal registry.
    presentation_templates: std::collections::HashMap<
        postretro_entities::PresentationTemplateHandle,
        PresentationTemplate,
    >,
    /// Unknown handles can arrive from future producers. Warn once and leave
    /// them invisible instead of failing a render frame.
    warned_missing_presentation_templates:
        std::collections::HashSet<postretro_entities::PresentationTemplateHandle>,
}

impl UiPass {
    pub fn new(device: &GpuDevice, queue: &wgpu::Queue, color_format: wgpu::TextureFormat) -> Self {
        let bind_group_layout = pipelines::create_quad_bind_group_layout(device);
        let ring_bind_group_layout = pipelines::create_ring_bind_group_layout(device);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("UI Quad Shader"),
            source: wgpu::ShaderSource::Wgsl(UI_QUAD_WGSL.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("UI Quad Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let opaque_pipeline = pipelines::create_ui_quad_pipeline(
            device,
            &pipeline_layout,
            &shader,
            color_format,
            true,
            "UI Quad Pipeline",
        );
        let translucent_pipeline = pipelines::create_ui_quad_pipeline(
            device,
            &pipeline_layout,
            &shader,
            color_format,
            false,
            "UI Quad Translucent Pipeline",
        );

        let ring_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("UI Ring Shader"),
            source: wgpu::ShaderSource::Wgsl(UI_RING_WGSL.into()),
        });
        let ring_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("UI Ring Pipeline Layout"),
            bind_group_layouts: &[Some(&ring_bind_group_layout)],
            immediate_size: 0,
        });
        let ring_pipeline = pipelines::create_ui_ring_pipeline(
            device,
            &ring_pipeline_layout,
            &ring_shader,
            color_format,
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("UI Quad Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let uniform_buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("UI Quad Uniform"),
            contents: bytemuck::bytes_of(&UiUniform {
                viewport: [1.0, 1.0],
                _pad: [0.0, 0.0],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("UI Quad Instance Buffer"),
            size: (INITIAL_INSTANCE_CAPACITY * INSTANCE_SIZE) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ring_instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("UI Ring Instance Buffer"),
            size: (INITIAL_INSTANCE_CAPACITY * RING_INSTANCE_SIZE) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let ring_bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("UI Ring Bind Group"),
            layout: &ring_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // 1×1 white texel: solid panels sample this so they share the image
        // batch's pipeline. White encodes to white under sRGB, so the tint color
        // passes through untouched. Uploaded as a standard UI RGBA8 texture.
        let white = UiTexture {
            data: vec![255, 255, 255, 255],
            width: 1,
            height: 1,
        };
        let white_texture = upload_ui_texture(device, queue, &white);
        let white_view = white_texture.create_view(&Default::default());

        let white_bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("UI White Panel Bind Group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        // Letters and shadows — their own pipelines and atlases, constructed here
        // so `TextAtlas` builds in `Renderer::new` rather than on the first
        // shaped frame. The CPU `FontSystem` is session-owned.
        let text = UiTextRenderer::new(
            device,
            queue,
            color_format,
            pipelines::ui_depth_stencil_state(false),
            &uniform_buffer,
        );

        Self {
            opaque_pipeline,
            translucent_pipeline,
            ring_pipeline,
            uniform_buffer,
            instance_buffer,
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            ring_instance_buffer,
            ring_instance_capacity: INITIAL_INSTANCE_CAPACITY,
            ring_bind_group,
            _white: white_texture,
            white_bind_group,
            image_bind_group_layout: bind_group_layout.clone(),
            image_sampler: sampler.clone(),
            text,
            depth_texture: None,
            depth_view: None,
            depth_size: [0, 0],
            gameplay_trees: Vec::new(),
            presentation_layouts: std::collections::HashMap::new(),
            presentation_draw: tree::UiDrawData::default(),
            presentation_layout_generation: 0,
            presentation_templates: std::collections::HashMap::new(),
            warned_missing_presentation_templates: std::collections::HashSet::new(),
        }
    }

    /// Bind group for solid-color panels — samples the 1×1 white texel. Pass
    /// this as a `UiBatch::bind_group` for the panel batch.
    pub fn white_bind_group(&self) -> &wgpu::BindGroup {
        &self.white_bind_group
    }

    /// Mark the command buffer containing the UI encode as submitted. The debug
    /// text guard resets here, not at `encode` entry, so two UI encodes recorded
    /// before one submit trip the guard, whether or not either prepared a span.
    pub fn mark_submitted(&mut self) {
        self.text.reset_prepare_guard();
    }

    #[cfg(test)]
    pub(crate) fn text_prepared_spans_for_test(&self) -> Vec<(usize, usize)> {
        self.text.prepared_spans_for_test()
    }

    #[cfg(test)]
    pub(crate) fn text_for_test(&mut self) -> &mut UiTextRenderer {
        &mut self.text
    }

    #[cfg(test)]
    pub(crate) fn text_prepare_counts_for_test(&self) -> Vec<((usize, usize), u8)> {
        self.text.prepare_counts_for_test()
    }

    /// Record a whole-frame `UiComposition` (every modal-stack layer's quad
    /// batches + text runs, in painter order) into `view`. The encode boundary is
    /// the COMPOSITION, not one layer — a caller cannot loop `encode` per layer, so
    /// the historical cross-layer glyphon vertex-buffer clobber is unrepresentable
    /// here. See `UiComposition` for the one coordinated prepare phase and
    /// disjoint per-command GPU-buffer invariant.
    ///
    /// Single color target plus a private UI depth target; the caller's `load` op
    /// controls whether the color target (the UI layer) is cleared first. The depth target is
    /// always cleared. `load` rides alongside `&UiComposition` because
    /// clear-vs-load is a target concern, not a composition one.
    ///
    /// Quad, image, ring, and text batches record in their mixed paint-stream
    /// order. Consecutive text runs in one layer remain batched, while shapes and
    /// layer boundaries split text into independently prepared spans so
    /// translucent source-over blending follows the authored order. Spans whose
    /// inputs changed shape and prepare, and an atlas reclaim prepares every
    /// live span, all BEFORE the pass opens (it needs `device`/`queue`, not the
    /// pass); the rest draw retained vertices.
    /// With no UI draws the pass still opens so the caller's `load` op lands.
    /// Counts one UI frame on `font_system`, with text or without: its cache of
    /// shaped words cleans up on that count.
    /// Returns what the text prepare phase did, for the timing count.
    // Wide by necessity: the GPU handles (device/queue/encoder/view), the
    // viewport, the target's `load` op, and the whole-frame `UiComposition` are
    // all distinct encode inputs; bundling them into a builder would obscure the
    // single-pass contract for gameplay UI composition.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        font_system: &mut FontSystem,
        device: &GpuDevice,
        queue: &UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        viewport: [u32; 2],
        load: wgpu::LoadOp<wgpu::Color>,
        composition: &UiComposition<'_>,
        timestamps: UiPassTimestamps<'_>,
    ) -> TextPrepareStats {
        self.text.begin_encode();
        // Keep ordered batch/text slices internal to the pass. The public
        // boundary takes the whole composition so caller-side per-layer encode
        // loops stay unrepresentable.
        let batches: &[OrderedUiBatch<'_>] = &composition.batches;
        let ring_batches: &[OrderedRingBatch] = &composition.ring_batches;
        let texts: &[UiText] = &composition.texts;

        queue.write_buffer(
            &self.uniform_buffer,
            0,
            bytemuck::bytes_of(&UiUniform {
                viewport: [viewport[0] as f32, viewport[1] as f32],
                _pad: [0.0, 0.0],
            }),
        );

        // Give each batch its OWN region of the instance buffer, sized to the
        // SUM of all batch instance counts. The deferred upload batch lands
        // every write (last-wins per region) before the submitted draws execute.
        // Writing each batch to offset 0 would have every draw read the LAST
        // batch's data — recording a draw between writes does not snapshot the
        // buffer, since the writes resolve on the queue timeline, not the
        // command-recording timeline. Disjoint per-batch regions sidestep this.
        let total_instances: usize = batches.iter().map(|b| b.instances.len()).sum();
        if total_instances > self.instance_capacity {
            self.grow_instance_buffer(device, total_instances);
        }
        let total_ring_instances: usize = ring_batches.iter().map(|b| b.instances.len()).sum();
        if total_ring_instances > self.ring_instance_capacity {
            self.grow_ring_instance_buffer(device, total_ring_instances);
        }

        // --- Prepare changed text spans BEFORE the pass opens --------------
        // A changed span shapes and prepares (CPU layout + atlas upload); an
        // unchanged one keeps its retained vertices. All of it completes before
        // `begin_render_pass`; the `render` calls below only record draws.
        let text_spans: Vec<TextSpan<'_>> = composition
            .text_batches
            .iter()
            .map(|batch| TextSpan {
                layer: batch.slot.layer,
                span: batch.span,
                texts: &texts[batch.range.clone()],
                depth: composition.painter_depth(batch.slot),
                clips: &composition.text_clips[batch.range.clone()],
            })
            .collect();
        // glyphon writes through the raw queue: its vertex writes are the
        // documented exception to the frame upload batch (ui.md §5).
        let mut text_stats =
            self.text
                .prepare_spans(font_system, device, queue.raw(), viewport, &text_spans);
        self.text.prepare_shadows(
            font_system,
            device,
            queue,
            encoder,
            viewport,
            &text_spans,
            timestamps.shadow_masks,
            &mut text_stats,
        );
        // Every UI frame encodes once, with or without text, so text laid out
        // but never drawn is cleaned up too.
        font_system.end_ui_frame();

        self.ensure_depth_target(device, viewport);
        let depth_view = self
            .depth_view
            .as_ref()
            .expect("UI depth target created before render pass");

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("UI Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: timestamps.ui,
            ..Default::default()
        });

        // Each shape batch concatenates into its own type-specific buffer region.
        // Commands then bind those disjoint regions in the retained mixed paint
        // order, without relying on a non-zero `first_instance`.
        let mut offset = 0u64;
        let mut ring_offset = 0u64;
        // Scroll viewports scissor their shape batches. The pass starts with
        // the full-layer scissor; it changes only when a command's clip does.
        let full_scissor = [0, 0, viewport[0].max(1), viewport[1].max(1)];
        let mut scissor = full_scissor;
        for command in &composition.commands {
            let clip = match *command {
                UiDrawCommand::Quad(batch_index) => batches[batch_index].clip,
                UiDrawCommand::Ring(batch_index) => ring_batches[batch_index].clip,
                // Text clips through its per-area `TextBounds`, so its span
                // draws under the full-layer scissor.
                UiDrawCommand::Text(_) => None,
            };
            let wanted = match clip {
                Some(clip) => scissor_for_clip(clip, viewport),
                None => Some(full_scissor),
            };
            // A clip that covers nothing skips the command; buffer offsets
            // advance only for written batches, so later ones stay aligned.
            let Some(rect) = wanted else {
                continue;
            };
            if rect != scissor {
                pass.set_scissor_rect(rect[0], rect[1], rect[2], rect[3]);
                scissor = rect;
            }
            match *command {
                UiDrawCommand::Quad(batch_index) => {
                    let ordered = &batches[batch_index];
                    if ordered.instances.is_empty() {
                        continue;
                    }
                    let depth = composition.painter_depth(ordered.slot);
                    let upload: Vec<GpuUiInstance> = ordered
                        .instances
                        .iter()
                        .map(|instance| GpuUiInstance::from_ui(instance, depth))
                        .collect();
                    let bytes: &[u8] = bytemuck::cast_slice(&upload);
                    queue.write_buffer(&self.instance_buffer, offset, bytes);
                    let pipeline = if ordered.writes_depth {
                        &self.opaque_pipeline
                    } else {
                        &self.translucent_pipeline
                    };
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, ordered.bind_group, &[]);
                    pass.set_vertex_buffer(0, self.instance_buffer.slice(offset..));
                    pass.draw(0..VERTS_PER_INSTANCE, 0..ordered.instances.len() as u32);
                    offset += bytes.len() as u64;
                }
                UiDrawCommand::Ring(batch_index) => {
                    let ordered = &ring_batches[batch_index];
                    if ordered.instances.is_empty() {
                        continue;
                    }
                    let depth = composition.painter_depth(ordered.slot);
                    let upload: Vec<GpuUiRingInstance> = ordered
                        .instances
                        .iter()
                        .map(|instance| GpuUiRingInstance::from_ui(instance, depth))
                        .collect();
                    let bytes: &[u8] = bytemuck::cast_slice(&upload);
                    queue.write_buffer(&self.ring_instance_buffer, ring_offset, bytes);
                    pass.set_pipeline(&self.ring_pipeline);
                    pass.set_bind_group(0, &self.ring_bind_group, &[]);
                    pass.set_vertex_buffer(0, self.ring_instance_buffer.slice(ring_offset..));
                    pass.draw(
                        0..RING_VERTS_PER_INSTANCE,
                        0..ordered.instances.len() as u32,
                    );
                    ring_offset += bytes.len() as u64;
                }
                UiDrawCommand::Text(batch_index) => {
                    let batch = &composition.text_batches[batch_index];
                    self.text
                        .render_span(batch.slot.layer, batch.span, &mut pass);
                }
            }
        }
        drop(pass);
        text_stats
    }

    fn ensure_depth_target(&mut self, device: &GpuDevice, viewport: [u32; 2]) {
        let size = [viewport[0].max(1), viewport[1].max(1)];
        if self.depth_view.is_some() && self.depth_size == size {
            return;
        }

        let _claim = postretro_memory::family(postretro_memory::Family::Ui);
        let texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("UI Depth Texture"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: UI_DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.depth_texture = Some(texture);
        self.depth_view = Some(view);
        self.depth_size = size;
    }

    fn grow_instance_buffer(&mut self, device: &GpuDevice, needed: usize) {
        let mut capacity = self.instance_capacity.max(1);
        while capacity < needed {
            capacity *= 2;
        }
        let _claim = postretro_memory::family(postretro_memory::Family::Ui);
        self.instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("UI Quad Instance Buffer"),
            size: (capacity * INSTANCE_SIZE) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.instance_capacity = capacity;
    }

    fn grow_ring_instance_buffer(&mut self, device: &GpuDevice, needed: usize) {
        let mut capacity = self.ring_instance_capacity.max(1);
        while capacity < needed {
            capacity *= 2;
        }
        let _claim = postretro_memory::family(postretro_memory::Family::Ui);
        self.ring_instance_buffer = device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("UI Ring Instance Buffer"),
            size: (capacity * RING_INSTANCE_SIZE) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.ring_instance_capacity = capacity;
    }
}

fn painter_depth(order: usize, order_count: usize) -> f32 {
    if order_count == 0 {
        return 0.0;
    }
    1.0 - ((order as f32 + 1.0) / (order_count as f32 + 1.0))
}

impl UiPass {
    /// Upload an RGBA8 image for `image` widgets: its texture and the bind
    /// group its batches bind, laid out like the white texel's.
    pub(crate) fn upload_image(
        &self,
        device: &GpuDevice,
        queue: &wgpu::Queue,
        image: &UiTexture,
    ) -> (GpuTexture, wgpu::BindGroup) {
        let texture = upload_ui_texture(device, queue, image);
        let view = texture.create_view(&Default::default());
        let bind_group = device.new_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("UI Image Bind Group"),
            layout: &self.image_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.image_sampler),
                },
            ],
        });
        (texture, bind_group)
    }
}

/// Upload a CPU RGBA8 `UiTexture` and return the GPU texture. sRGB format so
/// image content decodes on sample (white encodes to white, so the panel texel
/// stays neutral). Kept local so the UI pass owns its own upload path. Used here
/// for the 1×1 white texel; the boot splash logo uploads through its own
/// renderer-owned `BootSplashPass::install_logo`.
fn upload_ui_texture(device: &GpuDevice, queue: &wgpu::Queue, tex: &UiTexture) -> GpuTexture {
    let size = wgpu::Extent3d {
        width: tex.width,
        height: tex.height,
        depth_or_array_layers: 1,
    };
    let _claim = postretro_memory::family(postretro_memory::Family::Ui);
    let texture = device.new_texture(&wgpu::TextureDescriptor {
        label: Some("UI Texture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &tex.data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * tex.width),
            rows_per_image: Some(tex.height),
        },
        size,
    );
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_quad_wgsl_parses_and_validates() {
        let module =
            naga::front::wgsl::parse_str(UI_QUAD_WGSL).expect("ui_quad.wgsl should parse as WGSL");
        let has_vs = module
            .entry_points
            .iter()
            .any(|ep| ep.name == "vs_main" && ep.stage == naga::ShaderStage::Vertex);
        let has_fs = module
            .entry_points
            .iter()
            .any(|ep| ep.name == "fs_main" && ep.stage == naga::ShaderStage::Fragment);
        assert!(has_vs, "ui_quad.wgsl must export @vertex vs_main");
        assert!(has_fs, "ui_quad.wgsl must export @fragment fs_main");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("ui_quad.wgsl must pass naga validation");
    }

    #[test]
    fn ui_ring_wgsl_parses_and_validates() {
        let module =
            naga::front::wgsl::parse_str(UI_RING_WGSL).expect("ui_ring.wgsl should parse as WGSL");
        let has_vs = module
            .entry_points
            .iter()
            .any(|ep| ep.name == "vs_main" && ep.stage == naga::ShaderStage::Vertex);
        let has_fs = module
            .entry_points
            .iter()
            .any(|ep| ep.name == "fs_main" && ep.stage == naga::ShaderStage::Fragment);
        assert!(has_vs, "ui_ring.wgsl must export @vertex vs_main");
        assert!(has_fs, "ui_ring.wgsl must export @fragment fs_main");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("ui_ring.wgsl must pass naga validation");
    }

    #[test]
    fn image_registry_exposes_registered_natural_sizes_to_layout() {
        let mut registry = UiImageRegistry::default();
        assert_eq!(registry.image_sizes_generation(), 0);

        registry.register_size_for_test("ui/icon", [32, 16]);

        assert_eq!(
            registry.image_sizes().get("ui/icon").copied(),
            Some([32.0, 16.0]),
            "layout must receive natural image sizes from the renderer registry"
        );
        assert_eq!(registry.image_sizes_generation(), 1);

        registry.register_size_for_test("ui/icon", [32, 16]);
        assert_eq!(
            registry.image_sizes_generation(),
            1,
            "re-registering the same size must not invalidate retained layout"
        );
    }
}
