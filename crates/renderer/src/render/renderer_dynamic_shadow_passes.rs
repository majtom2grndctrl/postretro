// Spot/cube dynamic and promoted shadow-depth pass recording.
// See: context/lib/rendering_pipeline.md §7.1

use super::*;
use crate::render::mesh_depth::MeshDepthInstanceFilter;
use crate::render::shadow_world_draws::{
    RegionWorld, ShadowRegion, WorldDepthBindings, classify_cube, classify_spot,
};

/// Adds actual entity-depth draws to the pool total and, for a promoted slot,
/// to its promoted subset.
pub(super) fn tally_entity_occluder_submissions(
    pool_total: &mut u32,
    promoted_total: Option<&mut u32>,
    submitted: u32,
) {
    *pool_total += submitted;
    if let Some(promoted_total) = promoted_total {
        *promoted_total += submitted;
    }
}

impl Renderer {
    pub(super) fn record_spot_shadow_depth(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        mesh_frame_plan: Option<&mesh_instances::MeshFramePlan>,
    ) {
        let Self {
            full, cpu_frame, ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let Some(level) = full.level.as_mut() else {
            return;
        };
        let stride = full.shadow_vs_stride;
        let draw_world = level.has_geometry && level.index_count > 0;
        let cache_plan = &full.promoted_depth_cache_frame_plan;
        let dynamic_cache_plan = full.dynamic_depth_cache_frame_plan;
        full.dynamic_depth_cache_diagnostics.frame = Default::default();
        level.shadow_world.begin_frame();
        full.dynamic_depth_cache_diagnostics.frame.cached_spots =
            dynamic_cache_plan.spot().len() as u32;
        // One pair spans the whole pool loop because cached and uncached slots
        // interleave. The label reports an upper bound, including entity passes
        // and promoted work; counters identify the world work actually saved.
        if !dynamic_cache_plan.spot().is_empty()
            && let Some(timing) = &full.frame_timing
        {
            timing.write_encoder_start(encoder, full.cutout_shadow_spike.spot_pair());
        }
        let occupied_slots = full
            .spot_shadow_pool
            .slot_cone_matrices
            .map(|matrix| matrix.is_some());

        // Reset the per-frame entity-occluder counter; the per-slot entity
        // cone cull tallies into it below — pure CPU, no GPU readback.
        full.spot_entity_occluders_submitted = 0;

        for (slot, occupied) in occupied_slots.into_iter().enumerate() {
            if !occupied {
                continue;
            }
            let slot = slot as u32;
            let Some(cone_matrix) = full.spot_shadow_pool.slot_cone_matrices[slot as usize] else {
                continue;
            };
            let region_world = classify_spot(slot, cache_plan, &dynamic_cache_plan);
            if let RegionWorld::Promoted(plan) = region_world {
                // Open the coarse promoted-depth-cache GPU-timing pair lazily on the
                // first promoted slot; it closes at the end of the cube loop.
                // This span is an UPPER BOUND: interleaved dynamic spot slots
                // and the whole cube dynamic-shadow loop fall inside it. A tight
                // bracket over only the promoted cache-render + entity
                // regions would need per-region accumulation — promoted and
                // dynamic slots interleave in the sorted slot order, and one
                // timestamp pair (`[2i, 2i+1]`) cannot sum disjoint spans (a
                // second open/close overwrites the first). So the pair stays
                // coarse by design.
                if !full.promoted_depth_cache_timing_open {
                    if let Some(timing) = &full.frame_timing {
                        timing.write_encoder_start(encoder, TIMING_PAIR_PROMOTED_DEPTH_CACHE);
                    }
                    full.promoted_depth_cache_timing_open = true;
                }
                if region_world.draws_world() {
                    {
                        let cache_view = full
                            .promoted_depth_cache
                            .as_ref()
                            .expect("promoted spot plan implies cache allocated")
                            .spot_view(plan);
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("Promoted Spot World Depth Cache Pass"),
                            color_attachments: &[],
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: cache_view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(1.0),
                                        store: wgpu::StoreOp::Store,
                                    }),
                                    stencil_ops: None,
                                },
                            ),
                            timestamp_writes: None,
                            ..Default::default()
                        });
                        if draw_world {
                            level.shadow_world.record(
                                &mut pass,
                                cpu_frame,
                                ShadowRegion::Spot(slot),
                                &cone_matrix,
                                WorldDepthBindings {
                                    pipeline: &full.shadow_depth_pipeline,
                                    bind_group: &full.shadow_vs_bind_group,
                                    dynamic_offset: slot * stride,
                                    vertex_buffer: &level.vertex_buffer,
                                    index_buffer: &level.index_buffer,
                                },
                            );
                        }
                    }
                    full.promoted_depth_cache
                        .as_mut()
                        .expect("promoted spot plan implies cache allocated")
                        .mark_spot_world_rendered(plan);
                }

                let view = &full.spot_shadow_pool.textures.views[slot as usize];
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Promoted Spot Entity Shadow Depth Pass"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    ..Default::default()
                });
                if full.spot_shadow_pool.slot_entity_eligible[slot as usize]
                    && (mesh_frame_plan.is_some() || !full.mover_occluder_aabbs.is_empty())
                {
                    let cone_planes =
                        postretro_render_data::cone_frustum::cone_frustum_planes(&cone_matrix);
                    if let Some(mesh_plan) = &mesh_frame_plan {
                        let submitted = full.mesh_pass.record_skinned_depth(
                            &mut pass,
                            &level.models,
                            mesh_plan,
                            MeshDepthInstanceFilter::AllRetained,
                            &full.shadow_vs_bind_group,
                            slot * stride,
                            &cone_planes,
                        );
                        tally_entity_occluder_submissions(
                            &mut full.spot_entity_occluders_submitted,
                            Some(&mut full.promoted_entity_occluders_submitted),
                            submitted,
                        );
                    }
                    let submitted = full.rigid_occluder_depth.record_kinematic_movers(
                        &mut pass,
                        &full.kinematic_brush,
                        &level.kinematic,
                        &full.mover_occluder_aabbs,
                        &full.shadow_vs_bind_group,
                        slot * stride,
                        &cone_planes,
                    );
                    let submitted = submitted
                        + full.cutout_shadow_spike.record(
                            &mut pass,
                            full.rigid_occluder_depth.pipeline(),
                            &full.kinematic_brush,
                            &level.kinematic,
                            &level.gpu_textures,
                            &full.mover_occluder_aabbs,
                            &full.shadow_vs_bind_group,
                            slot * stride,
                            &cone_planes,
                        );
                    tally_entity_occluder_submissions(
                        &mut full.spot_entity_occluders_submitted,
                        Some(&mut full.promoted_entity_occluders_submitted),
                        submitted,
                    );
                }
                continue;
            }

            if let RegionWorld::Dynamic(plan) = region_world {
                if region_world.draws_world() {
                    {
                        let cache_view = full.dynamic_depth_cache.spot_view(plan);
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("Dynamic Spot World Depth Cache Pass"),
                            color_attachments: &[],
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: cache_view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(1.0),
                                        store: wgpu::StoreOp::Store,
                                    }),
                                    stencil_ops: None,
                                },
                            ),
                            timestamp_writes: None,
                            ..Default::default()
                        });
                        if draw_world {
                            level.shadow_world.record(
                                &mut pass,
                                cpu_frame,
                                ShadowRegion::Spot(slot),
                                &cone_matrix,
                                WorldDepthBindings {
                                    pipeline: &full.shadow_depth_pipeline,
                                    bind_group: &full.shadow_vs_bind_group,
                                    dynamic_offset: slot * stride,
                                    vertex_buffer: &level.vertex_buffer,
                                    index_buffer: &level.index_buffer,
                                },
                            );
                        }
                    }
                    full.dynamic_depth_cache
                        .state
                        .mark_spot_world_rendered(plan);
                } else {
                    full.dynamic_depth_cache_diagnostics.frame.world_pass_skips += 1;
                }

                dynamic_depth_cache::copy_cached_world_depth(
                    encoder,
                    full.dynamic_depth_cache
                        .spot_texture()
                        .expect("dynamic spot cache allocated"),
                    plan.cache_layer as u32,
                    &full.spot_shadow_pool.textures.array_texture,
                    slot,
                    full.spot_shadow_pool.textures.resolution,
                );
                let view = &full.spot_shadow_pool.textures.views[slot as usize];
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(
                        full.cutout_shadow_spike
                            .spot_pass_label("Dynamic Spot Entity Shadow Depth Pass"),
                    ),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    ..Default::default()
                });
                if full.spot_shadow_pool.slot_entity_eligible[slot as usize] {
                    let cone_planes =
                        postretro_render_data::cone_frustum::cone_frustum_planes(&cone_matrix);
                    if let Some(mesh_plan) = &mesh_frame_plan {
                        let submitted = full.mesh_pass.record_skinned_depth(
                            &mut pass,
                            &level.models,
                            mesh_plan,
                            MeshDepthInstanceFilter::DynamicCasters,
                            &full.shadow_vs_bind_group,
                            slot * stride,
                            &cone_planes,
                        );
                        tally_entity_occluder_submissions(
                            &mut full.spot_entity_occluders_submitted,
                            None,
                            submitted,
                        );
                    }
                    let submitted = full.rigid_occluder_depth.record_kinematic_movers(
                        &mut pass,
                        &full.kinematic_brush,
                        &level.kinematic,
                        &full.mover_occluder_aabbs,
                        &full.shadow_vs_bind_group,
                        slot * stride,
                        &cone_planes,
                    );
                    let submitted = submitted
                        + full.cutout_shadow_spike.record(
                            &mut pass,
                            full.rigid_occluder_depth.pipeline(),
                            &full.kinematic_brush,
                            &level.kinematic,
                            &level.gpu_textures,
                            &full.mover_occluder_aabbs,
                            &full.shadow_vs_bind_group,
                            slot * stride,
                            &cone_planes,
                        );
                    tally_entity_occluder_submissions(
                        &mut full.spot_entity_occluders_submitted,
                        None,
                        submitted,
                    );
                }
                continue;
            }

            let view = &full.spot_shadow_pool.textures.views[slot as usize];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(
                    full.cutout_shadow_spike
                        .spot_pass_label("Spot Shadow Depth Pass"),
                ),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                ..Default::default()
            });
            // An uncached live slot draws its reach every frame.
            if draw_world {
                level.shadow_world.record(
                    &mut pass,
                    cpu_frame,
                    ShadowRegion::Spot(slot),
                    &cone_matrix,
                    WorldDepthBindings {
                        pipeline: &full.shadow_depth_pipeline,
                        bind_group: &full.shadow_vs_bind_group,
                        dynamic_offset: slot * stride,
                        vertex_buffer: &level.vertex_buffer,
                        index_buffer: &level.index_buffer,
                    },
                );
            }

            // Entity occluders into the SAME slot. The skinned and rigid
            // depth paths share the slot's light-space bind group, dynamic
            // offset, and CPU cone planes.
            //
            // TWO gates (kept separate from pool-slot eligibility):
            //   1. `slot_entity_eligible[slot]` — the slot's light passes
            //      `entity_occluder_eligible` (dynamic + toggle on). An
            //      ineligible slot keeps its world shadow (already drawn
            //      above) but draws ZERO entity occluders.
            //   2. per-occluder cone cull — only bounds intersecting this
            //      slot's cone are submitted.
            if full.spot_shadow_pool.slot_entity_eligible[slot as usize] {
                let cone_planes =
                    postretro_render_data::cone_frustum::cone_frustum_planes(&cone_matrix);
                if let Some(plan) = &mesh_frame_plan {
                    let submitted = full.mesh_pass.record_skinned_depth(
                        &mut pass,
                        &level.models,
                        plan,
                        MeshDepthInstanceFilter::DynamicCasters,
                        &full.shadow_vs_bind_group,
                        slot * stride,
                        &cone_planes,
                    );
                    tally_entity_occluder_submissions(
                        &mut full.spot_entity_occluders_submitted,
                        None,
                        submitted,
                    );
                }
                let submitted = full.rigid_occluder_depth.record_kinematic_movers(
                    &mut pass,
                    &full.kinematic_brush,
                    &level.kinematic,
                    &full.mover_occluder_aabbs,
                    &full.shadow_vs_bind_group,
                    slot * stride,
                    &cone_planes,
                );
                let submitted = submitted
                    + full.cutout_shadow_spike.record(
                        &mut pass,
                        full.rigid_occluder_depth.pipeline(),
                        &full.kinematic_brush,
                        &level.kinematic,
                        &level.gpu_textures,
                        &full.mover_occluder_aabbs,
                        &full.shadow_vs_bind_group,
                        slot * stride,
                        &cone_planes,
                    );
                tally_entity_occluder_submissions(
                    &mut full.spot_entity_occluders_submitted,
                    None,
                    submitted,
                );
            }
        }
        if !dynamic_cache_plan.spot().is_empty()
            && let Some(timing) = &full.frame_timing
        {
            timing.write_encoder_end(encoder, full.cutout_shadow_spike.spot_pair());
        }
    }

    /// Cube point-light shadow depth loop: clear every occupied live-pool face
    /// to the far plane. Uncached slots draw static world plus eligible entity
    /// occluders. A cold dynamic-cache slot draws static world into its cache,
    /// then copies it to the live pool before entity occluders draw. Warm slots
    /// perform only the copy and entity draw. Caller gates on `render_world`.
    pub(super) fn record_cube_shadow_depth(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        mesh_frame_plan: Option<&mesh_instances::MeshFramePlan>,
    ) {
        let Self {
            full, cpu_frame, ..
        } = self;
        let full = full
            .as_mut()
            .expect("renderer full-init must complete before full-ready paths run");
        let Some(level) = full.level.as_mut() else {
            return;
        };
        let cache_plan = &full.promoted_depth_cache_frame_plan;
        let dynamic_cache_plan = full.dynamic_depth_cache_frame_plan;
        full.dynamic_depth_cache_diagnostics.frame.cached_cubes =
            dynamic_cache_plan.cube().len() as u32;
        if !dynamic_cache_plan.cube().is_empty()
            && let Some(timing) = &full.frame_timing
        {
            timing.write_encoder_start(encoder, full.cutout_shadow_spike.cube_pair());
        }
        if let Some(pool) = &full.cube_shadow_pool {
            let stride = full.shadow_vs_stride;
            let draw_world = level.has_geometry && level.index_count > 0;

            for layer in 0..pool.face_matrices.len() {
                let face_matrix_opt = pool.face_matrices[layer];
                // Only occupied faces are touched; every occupied live-pool face
                // gets its Clear(1.0) far-plane baseline this frame, mesh plan or
                // not. A warm dynamic-cache face does not draw static world here;
                // it redraws only live entity occluders. See
                // `cube_shadow::cube_face_needs_clear` for why the clear must not
                // be gated on the plan.
                if !crate::lighting::cube_shadow::cube_face_needs_clear(face_matrix_opt.is_some()) {
                    continue;
                }
                let face_matrix = face_matrix_opt.expect("face_needs_clear implies occupied");
                let slot = layer / crate::lighting::cube_shadow::CUBE_FACES;
                let face = layer % crate::lighting::cube_shadow::CUBE_FACES;
                let region_world = classify_cube(slot as u32, cache_plan, &dynamic_cache_plan);

                if let RegionWorld::Promoted(plan) = region_world {
                    // Same coarse promoted-depth-cache timing pair as the spot loop
                    // (see its open site): opens here only when no promoted spot
                    // opened it first. Still the same upper-bound span.
                    if !full.promoted_depth_cache_timing_open {
                        if let Some(timing) = &full.frame_timing {
                            timing.write_encoder_start(encoder, TIMING_PAIR_PROMOTED_DEPTH_CACHE);
                        }
                        full.promoted_depth_cache_timing_open = true;
                    }
                    if region_world.draws_world() {
                        {
                            let cache_view = full
                                .promoted_depth_cache
                                .as_ref()
                                .expect("promoted cube plan implies cache allocated")
                                .cube_face_view(plan, face);
                            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("Promoted Cube World Depth Cache Pass"),
                                color_attachments: &[],
                                depth_stencil_attachment: Some(
                                    wgpu::RenderPassDepthStencilAttachment {
                                        view: cache_view,
                                        depth_ops: Some(wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(1.0),
                                            store: wgpu::StoreOp::Store,
                                        }),
                                        stencil_ops: None,
                                    },
                                ),
                                timestamp_writes: None,
                                ..Default::default()
                            });

                            if draw_world {
                                level.shadow_world.record(
                                    &mut pass,
                                    cpu_frame,
                                    ShadowRegion::CubeFace(layer as u32),
                                    &face_matrix,
                                    WorldDepthBindings {
                                        pipeline: &full.shadow_depth_pipeline,
                                        bind_group: &full.cube_shadow_vs_bind_group,
                                        dynamic_offset: layer as u32 * stride,
                                        vertex_buffer: &level.vertex_buffer,
                                        index_buffer: &level.index_buffer,
                                    },
                                );
                            }
                        }
                        if face + 1 == crate::lighting::cube_shadow::CUBE_FACES {
                            full.promoted_depth_cache
                                .as_mut()
                                .expect("promoted cube plan implies cache allocated")
                                .mark_cube_world_rendered(plan);
                        }
                    }

                    let view = &pool.face_views[layer];
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Promoted Cube Entity Shadow Depth Pass"),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        ..Default::default()
                    });
                    if pool.slot_entity_eligible[slot]
                        && (mesh_frame_plan.is_some() || !full.mover_occluder_aabbs.is_empty())
                    {
                        let face_planes =
                            postretro_render_data::cone_frustum::cone_frustum_planes(&face_matrix);
                        if let Some(mesh_plan) = &mesh_frame_plan {
                            let submitted = full.mesh_pass.record_skinned_depth(
                                &mut pass,
                                &level.models,
                                mesh_plan,
                                MeshDepthInstanceFilter::AllRetained,
                                &full.cube_shadow_vs_bind_group,
                                layer as u32 * stride,
                                &face_planes,
                            );
                            tally_entity_occluder_submissions(
                                &mut full.cube_entity_occluders_submitted,
                                Some(&mut full.promoted_entity_occluders_submitted),
                                submitted,
                            );
                        }
                        let submitted = full.rigid_occluder_depth.record_kinematic_movers(
                            &mut pass,
                            &full.kinematic_brush,
                            &level.kinematic,
                            &full.mover_occluder_aabbs,
                            &full.cube_shadow_vs_bind_group,
                            layer as u32 * stride,
                            &face_planes,
                        );
                        let submitted = submitted
                            + full.cutout_shadow_spike.record(
                                &mut pass,
                                full.rigid_occluder_depth.pipeline(),
                                &full.kinematic_brush,
                                &level.kinematic,
                                &level.gpu_textures,
                                &full.mover_occluder_aabbs,
                                &full.cube_shadow_vs_bind_group,
                                layer as u32 * stride,
                                &face_planes,
                            );
                        tally_entity_occluder_submissions(
                            &mut full.cube_entity_occluders_submitted,
                            Some(&mut full.promoted_entity_occluders_submitted),
                            submitted,
                        );
                    }
                    continue;
                }

                if let RegionWorld::Dynamic(plan) = region_world {
                    if region_world.draws_world() {
                        {
                            let cache_view = full.dynamic_depth_cache.cube_view(plan, face);
                            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("Dynamic Cube World Depth Cache Pass"),
                                color_attachments: &[],
                                depth_stencil_attachment: Some(
                                    wgpu::RenderPassDepthStencilAttachment {
                                        view: cache_view,
                                        depth_ops: Some(wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(1.0),
                                            store: wgpu::StoreOp::Store,
                                        }),
                                        stencil_ops: None,
                                    },
                                ),
                                timestamp_writes: None,
                                ..Default::default()
                            });
                            if draw_world {
                                level.shadow_world.record(
                                    &mut pass,
                                    cpu_frame,
                                    ShadowRegion::CubeFace(layer as u32),
                                    &face_matrix,
                                    WorldDepthBindings {
                                        pipeline: &full.shadow_depth_pipeline,
                                        bind_group: &full.cube_shadow_vs_bind_group,
                                        dynamic_offset: layer as u32 * stride,
                                        vertex_buffer: &level.vertex_buffer,
                                        index_buffer: &level.index_buffer,
                                    },
                                );
                            }
                        }
                        if face + 1 == crate::lighting::cube_shadow::CUBE_FACES {
                            full.dynamic_depth_cache
                                .state
                                .mark_cube_world_rendered(plan);
                        }
                    } else {
                        full.dynamic_depth_cache_diagnostics.frame.world_pass_skips += 1;
                    }

                    dynamic_depth_cache::copy_cached_world_depth(
                        encoder,
                        full.dynamic_depth_cache
                            .cube_texture()
                            .expect("dynamic cube cache allocated"),
                        dynamic_depth_cache::DynamicDepthCache::cube_face_layer(plan, face) as u32,
                        &pool.array_texture,
                        layer as u32,
                        crate::lighting::cube_shadow::CUBE_FACE_RESOLUTION,
                    );
                    let view = &pool.face_views[layer];
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(
                            full.cutout_shadow_spike
                                .cube_pass_label("Dynamic Cube Entity Shadow Depth Pass"),
                        ),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        ..Default::default()
                    });
                    if pool.slot_entity_eligible[slot] {
                        let face_planes =
                            postretro_render_data::cone_frustum::cone_frustum_planes(&face_matrix);
                        if let Some(mesh_plan) = &mesh_frame_plan {
                            let submitted = full.mesh_pass.record_skinned_depth(
                                &mut pass,
                                &level.models,
                                mesh_plan,
                                MeshDepthInstanceFilter::DynamicCasters,
                                &full.cube_shadow_vs_bind_group,
                                layer as u32 * stride,
                                &face_planes,
                            );
                            tally_entity_occluder_submissions(
                                &mut full.cube_entity_occluders_submitted,
                                None,
                                submitted,
                            );
                        }
                        let submitted = full.rigid_occluder_depth.record_kinematic_movers(
                            &mut pass,
                            &full.kinematic_brush,
                            &level.kinematic,
                            &full.mover_occluder_aabbs,
                            &full.cube_shadow_vs_bind_group,
                            layer as u32 * stride,
                            &face_planes,
                        );
                        let submitted = submitted
                            + full.cutout_shadow_spike.record(
                                &mut pass,
                                full.rigid_occluder_depth.pipeline(),
                                &full.kinematic_brush,
                                &level.kinematic,
                                &level.gpu_textures,
                                &full.mover_occluder_aabbs,
                                &full.cube_shadow_vs_bind_group,
                                layer as u32 * stride,
                                &face_planes,
                            );
                        tally_entity_occluder_submissions(
                            &mut full.cube_entity_occluders_submitted,
                            None,
                            submitted,
                        );
                    }
                    continue;
                }

                let view = &pool.face_views[layer];
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(
                        full.cutout_shadow_spike
                            .cube_pass_label("Cube Shadow Depth Pass"),
                    ),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    ..Default::default()
                });

                // WORLD geometry into this face, so static occluders (crates,
                // pillars) shadow under dynamic point lights exactly as they do
                // under pooled dynamic spots. Same depth-only pipeline; the
                // face's light-space matrix is selected via the cube VS
                // uniform's dynamic offset, and its reach comes from the same
                // matrix.
                if draw_world {
                    level.shadow_world.record(
                        &mut pass,
                        cpu_frame,
                        ShadowRegion::CubeFace(layer as u32),
                        &face_matrix,
                        WorldDepthBindings {
                            pipeline: &full.shadow_depth_pipeline,
                            bind_group: &full.cube_shadow_vs_bind_group,
                            dynamic_offset: layer as u32 * stride,
                            vertex_buffer: &level.vertex_buffer,
                            index_buffer: &level.index_buffer,
                        },
                    );
                }

                // Entity occluders into the SAME face, gated on the
                // slot's entity eligibility (the per-light
                // `casts_entity_shadows` toggle) — the same occluder split as
                // the spot path: an ineligible slot keeps its world shadow but
                // draws zero entity occluders. With neither draw the face still
                // holds its Clear(1.0) baseline, so an occluder-free cube reads
                // as fully lit (shadow factor 1.0).
                if pool.slot_entity_eligible[slot] {
                    // Face frustum planes from the same matrix uploaded to the cube
                    // VS uniform buffer — one source of truth for cull + projection.
                    let face_planes =
                        postretro_render_data::cone_frustum::cone_frustum_planes(&face_matrix);
                    if let Some(plan) = &mesh_frame_plan {
                        let submitted = full.mesh_pass.record_skinned_depth(
                            &mut pass,
                            &level.models,
                            plan,
                            MeshDepthInstanceFilter::DynamicCasters,
                            &full.cube_shadow_vs_bind_group,
                            layer as u32 * stride,
                            &face_planes,
                        );
                        tally_entity_occluder_submissions(
                            &mut full.cube_entity_occluders_submitted,
                            None,
                            submitted,
                        );
                    }
                    let submitted = full.rigid_occluder_depth.record_kinematic_movers(
                        &mut pass,
                        &full.kinematic_brush,
                        &level.kinematic,
                        &full.mover_occluder_aabbs,
                        &full.cube_shadow_vs_bind_group,
                        layer as u32 * stride,
                        &face_planes,
                    );
                    let submitted = submitted
                        + full.cutout_shadow_spike.record(
                            &mut pass,
                            full.rigid_occluder_depth.pipeline(),
                            &full.kinematic_brush,
                            &level.kinematic,
                            &level.gpu_textures,
                            &full.mover_occluder_aabbs,
                            &full.cube_shadow_vs_bind_group,
                            layer as u32 * stride,
                            &face_planes,
                        );
                    tally_entity_occluder_submissions(
                        &mut full.cube_entity_occluders_submitted,
                        None,
                        submitted,
                    );
                }
            }
        }
        if !dynamic_cache_plan.cube().is_empty()
            && let Some(timing) = &full.frame_timing
        {
            timing.write_encoder_end(encoder, full.cutout_shadow_spike.cube_pair());
        }
        full.cutout_shadow_spike.end_frame();
        full.dynamic_depth_cache_diagnostics.frame.reach_walks = level.shadow_world.walks;
        full.dynamic_depth_cache_diagnostics
            .finish_frame(full.frame_timing.is_some());
        // Close the coarse promoted-depth-cache timing pair opened in either shadow
        // loop. The span is an upper bound over promoted work (see the spot
        // open site) — interleaved dynamic-shadow work is attributed here too.
        if full.promoted_depth_cache_timing_open {
            if let Some(timing) = &full.frame_timing {
                timing.write_encoder_end(encoder, TIMING_PAIR_PROMOTED_DEPTH_CACHE);
            }
            full.promoted_depth_cache_timing_open = false;
        }
    }
}
