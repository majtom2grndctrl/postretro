//! The fixture's compose frames, recorded from the light and movers a test
//! gives them, for a level a frame draws or a held one.

use super::*;
use crate::render::animated_direct_sh_compose::AnimatedDirectShDebugOverride;
use crate::render::direct_sh_compose::DirectShDebugOverride;
use crate::render::mover_travel::MoverTravel;
use crate::render::renderer_types::PromotedBakedLightState;
use crate::render::sh_streaming::ComposeInputs;
use postretro_render_cpu::frame_uniforms::compose_uniform_data;

/// What a fixture frame's rows compose from.
#[derive(Clone)]
pub(super) struct FrameLight {
    pub(super) mask: LightTermMask,
    pub(super) promotion: DirectShDebugOverride,
    pub(super) animated: AnimatedDirectShDebugOverride,
    /// The animation clock, in seconds.
    pub(super) time: f32,
    pub(super) movers: Vec<MoverTravel>,
    /// Each selected static light's promotion weight; empty leaves the
    /// fixture's zeroes.
    pub(super) static_weights: Vec<f32>,
    /// Each animated baked light's promotion.
    pub(super) animated_promotions: Vec<PromotedBakedLightState>,
}

impl FrameLight {
    pub(super) fn new(mask: LightTermMask) -> Self {
        Self::overridden(mask, false)
    }

    /// With both direct passes' debug overrides on, `direct` holding: each
    /// then has a term to compose with no promotion or animation running.
    pub(super) fn overridden(mask: LightTermMask, direct: bool) -> Self {
        Self {
            mask,
            promotion: DirectShDebugOverride {
                enabled: direct,
                selection_index: 0,
                weight: if direct { 0.25 } else { 0.0 },
            },
            animated: AnimatedDirectShDebugOverride {
                enabled: direct,
                light_index: 0,
            },
            time: 0.0,
            movers: Vec::new(),
            static_weights: Vec::new(),
            animated_promotions: Vec::new(),
        }
    }
}

/// Which rows a fixture frame may compose.
#[derive(Clone, Copy)]
pub(super) enum FrameRows {
    /// No frame draws the level.
    Held {
        row_passes: usize,
    },
    Drawn {
        gated: bool,
        whole: bool,
    },
}

impl UploadOrderSh {
    pub(crate) fn compose(&mut self, device: &GpuDevice, queue: &UploadQueue) {
        self.compose_frame(device, queue, true);
    }

    /// One frame's compose, `expect_rows` asserting it composed something
    /// (a stream history's frame may find every dirty row's data still out).
    pub(in crate::render::sh_streaming) fn compose_frame(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        expect_rows: bool,
    ) {
        let mut encoder = device.create_command_encoder(&Default::default());
        let before = queue.counts();
        self.record_compose(device, queue, &mut encoder, self.compose_mask(), true, true)
            .into_iter()
            .collect::<Result<Vec<()>, _>>()
            .expect("real streamed compose dispatch");
        if self.state.direct_compose_required {
            assert!(!expect_rows || self.state.snapshot().static_direct_compose.rows_composed > 0);
            assert!(
                !expect_rows || self.state.snapshot().animated_direct_compose.rows_composed > 0
            );
        }
        assert!(!expect_rows || self.state.snapshot().indirect_compose.rows_composed > 0);
        assert!(
            !expect_rows || queue.counts().writes > before.writes,
            "streamed compose grid stages its actual writer"
        );
        assert_eq!(queue.counts().direct_writes, before.direct_writes);
        queue.submit([encoder.finish()]);
        queue.assert_empty("streamed compose frame exit");
        if expect_rows {
            assert_eq!(queue.counts().batches, before.batches + 1);
        }
    }

    /// The mask [`Self::compose_frame`] composes under.
    fn compose_mask(&self) -> LightTermMask {
        let mut mask = LightTermMask::ALL;
        if self.state.direct_compose_required {
            mask.set_enabled(LightTermMask::SPECULAR, false);
        }
        mask
    }

    /// Plan one frame's compose under `mask` and record both dispatches, the
    /// indirect one first, as a frame does: what each came to. `gated` samples
    /// every row, and otherwise the frame's gates pass none. `whole` composes
    /// every resident row, changed or not.
    pub(super) fn record_compose(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        mask: LightTermMask,
        gated: bool,
        whole: bool,
    ) -> [Result<(), ShResidencyDrainError>; 2] {
        let light = FrameLight::overridden(mask, self.state.direct_compose_required);
        let rows = FrameRows::Drawn { gated, whole };
        self.record_lit_compose(device, queue, encoder, &light, rows)
    }

    /// [`Self::record_compose`] over `rows`, from `light`.
    pub(super) fn record_lit_compose(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        encoder: &mut wgpu::CommandEncoder,
        light: &FrameLight,
        rows: FrameRows,
    ) -> [Result<(), ShResidencyDrainError>; 2] {
        use crate::render::{ShSampleRegion, ShSampleRegionSets};
        use postretro_visibility::VisibleCells;
        let FrameLight {
            mask,
            promotion,
            animated,
            ..
        } = *light;
        let channel = &mut self.sh.mover_channel;
        channel.set_states(&light.movers);
        let mover_changes = channel.observe_t_changes().to_vec();
        channel.upload_t(queue);
        channel.commit_t_changes();
        if !light.static_weights.is_empty() {
            let bytes: Vec<u8> = (light.static_weights.iter())
                .flat_map(|weight| weight.to_ne_bytes())
                .collect();
            queue.write_buffer(&self.weights, 0, &bytes);
        }
        let animation = &self.sh.animation;
        let indirect_active = self.state.indirect_has_active_animation(animation);
        let animated_direct_active =
            self.state.direct_has_active_animation(animation) || animated.active();
        match rows {
            FrameRows::Held { row_passes } => self
                .state
                .prepare_held_compose(
                    row_passes,
                    &ComposeInputs {
                        indirect_active,
                        animated_direct_active,
                        light_term_mask: mask,
                        promotion_override: promotion,
                        animated_override: animated,
                        promoted_static_weights: &light.static_weights,
                        promoted_animated_states: &light.animated_promotions,
                        mover_changes: &mover_changes,
                    },
                )
                .expect("real held compose plan"),
            FrameRows::Drawn { gated, whole } => {
                let regions = [ShSampleRegion::new(
                    glam::Vec3::ZERO,
                    glam::Vec3::splat(8.0),
                )];
                let nothing = VisibleCells::Culled(Vec::new());
                self.state
                    .prepare_compose_frame(
                        ShSampleRegionSets {
                            visible_cells: if gated {
                                &VisibleCells::DrawAll
                            } else {
                                &nothing
                            },
                            fog_cells: &[],
                            movers: if gated { &regions } else { &[] },
                        },
                        None,
                        false,
                        false,
                        true,
                        whole,
                        indirect_active,
                        animated_direct_active,
                        mask,
                        promotion,
                        animated,
                        &light.static_weights,
                        &light.animated_promotions,
                        &mover_changes,
                    )
                    .expect("real streamed compose plan");
            }
        }
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("streamed compose inventory uniforms"),
            contents: &compose_uniform_data(light.time, mask),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("streamed compose inventory binding"),
            layout: &self.uniforms,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let indirect = self.state.dispatch_indirect_compose(
            queue,
            encoder,
            &binding,
            indirect_active,
            mask,
            None,
        );
        let direct = self.state.dispatch_direct_compose(
            queue,
            encoder,
            &binding,
            true,
            mask,
            promotion,
            animated,
            &light.animated_promotions,
            None,
            None,
        );
        [indirect, direct]
    }
}
