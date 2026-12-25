// The dev-tools frame: spatial diagnostics, the agent, trigger and door-occluder
// overlays, the egui debug panel, and the debug lines they draw.
// See: context/lib/rendering_pipeline.md §1

use glam::Mat4;
use postretro_entities::ScriptCtx;
use postretro_visibility::CameraCullVisibility;

use crate::scene_presentation::FrameView;
use crate::session::level_streaming::LevelStreaming;
use crate::{
    App, agent_diagnostics, door_occluder_diagnostics, drawable_visible_cell_mask,
    mover_diagnostics, netcode, render, trigger_diagnostics,
};

/// Tessellated debug UI and its pixels per point, drawn after the frame.
pub(super) type DebugUiFrame = Option<(Vec<egui::epaint::ClippedPrimitive>, f32)>;

/// Overlay content read from the registry before the debug UI runs.
struct Overlays {
    agent_geometry: Vec<agent_diagnostics::AgentOverlayGeometry>,
    agent_labels: Vec<agent_diagnostics::AgentOverlayLabel>,
    agent_rows: Vec<render::AgentDiagnosticsRow>,
    trigger_rows: Vec<render::TriggerDiagnosticsRow>,
    trigger_labels: Vec<trigger_diagnostics::TriggerOverlayLabel>,
    door_occluders: door_occluder_diagnostics::DoorOccluderDiagnostics,
}

/// Hands the renderer this frame's locator, cell sets and cull path.
pub(super) fn record_spatial_diagnostics(app: &mut App, view: FrameView<'_>) {
    let visible_cells = &view.visible.visible_cells;
    let fog_reachable = &view.visible.fog_reachable;
    let stats = &view.visible.stats;
    let render_eye_position = view.eye.camera.eye_position;
    let view_proj = view.eye.camera.view_projection;
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let locator = match app.level.as_ref() {
        Some(world) => {
            render::LocatorDiagnostics::Trace(world.trace_locate_cell(render_eye_position))
        }
        None => render::LocatorDiagnostics::NoLevel,
    };
    renderer.set_spatial_diagnostics(render::SpatialDiagnostics {
        current_cell: app.level.as_ref().map(|_| stats.camera_cell),
        portal_drawable_cells: render::SpatialCellSetDiagnostics::from_visible_cells(visible_cells),
        fog_reachable_cells: render::SpatialCellSetDiagnostics::from_cell_slice(fog_reachable),
        locator,
    });
    renderer.refresh_camera_cull_diagnostics(
        CameraCullVisibility {
            cells: visible_cells,
            path: stats.path,
        },
        view_proj,
    );
}

/// Runs the debug panel and overlays, then queues their debug lines.
pub(super) fn run(app: &mut App, script_ctx: &ScriptCtx, view: FrameView<'_>) -> DebugUiFrame {
    let overlays = collect_overlays(app, script_ctx, view.eye.camera.view_projection);
    let debug_ui_frame = run_debug_ui(app, &overlays);
    emit_debug_lines(app, script_ctx, view, &overlays.agent_geometry);
    debug_ui_frame
}

fn collect_overlays(app: &App, script_ctx: &ScriptCtx, view_proj: Mat4) -> Overlays {
    let renderer = app.renderer.as_ref().expect("render prep has a renderer");
    let session = app.session.as_ref().expect("running session installed");
    let (agent_overlay_geometry, agent_overlay_labels) = {
        let agent_overlay_state = renderer.agent_overlay_state();
        let diagnostics_visible = session
            .debug_ui
            .as_ref()
            .is_some_and(|debug_ui| debug_ui.is_visible());
        let include_geometry = agent_overlay_state.enabled
            && (agent_overlay_state.paths
                || agent_overlay_state.velocities
                || agent_overlay_state.destinations);
        let include_labels =
            diagnostics_visible || (agent_overlay_state.enabled && agent_overlay_state.labels);
        if include_geometry || include_labels {
            let registry = script_ctx.registry.borrow();
            let viewport_size_points = app
                .window_state
                .as_ref()
                .map(|ws| {
                    let size = ws.window.inner_size();
                    let scale_factor = ws.window.scale_factor() as f32;
                    egui::vec2(
                        size.width as f32 / scale_factor,
                        size.height as f32 / scale_factor,
                    )
                })
                .unwrap_or(egui::Vec2::ZERO);
            agent_diagnostics::collect_agent_overlay_snapshots_for_view(
                &registry,
                view_proj,
                viewport_size_points,
                include_geometry,
                include_labels,
            )
        } else {
            (Vec::new(), Vec::new())
        }
    };
    let agent_rows = agent_diagnostics::agent_overlay_diagnostics_rows(&agent_overlay_labels);
    let (trigger_rows, trigger_overlay_labels) = {
        let diagnostics_visible = session
            .debug_ui
            .as_ref()
            .is_some_and(|debug_ui| debug_ui.is_visible());
        if diagnostics_visible {
            let registry = script_ctx.registry.borrow();
            let viewport_size_points = app
                .window_state
                .as_ref()
                .map(|ws| {
                    let size = ws.window.inner_size();
                    let scale_factor = ws.window.scale_factor() as f32;
                    egui::vec2(
                        size.width as f32 / scale_factor,
                        size.height as f32 / scale_factor,
                    )
                })
                .unwrap_or(egui::Vec2::ZERO);
            (
                trigger_diagnostics::collect_trigger_diagnostics_rows(
                    &registry,
                    &session.trigger_volume_bridge,
                    &session.trigger_system,
                    &app.trigger_bindings,
                    &app.trigger_pool_report,
                ),
                trigger_diagnostics::collect_trigger_overlay_labels(
                    &registry,
                    &session.trigger_volume_bridge,
                    &session.trigger_system,
                    view_proj,
                    viewport_size_points,
                ),
            )
        } else {
            (Vec::new(), Vec::new())
        }
    };
    let door_occluder_diagnostics = {
        let diagnostics_visible = session
            .debug_ui
            .as_ref()
            .is_some_and(|debug_ui| debug_ui.is_visible());
        if diagnostics_visible {
            let registry = script_ctx.registry.borrow();
            door_occluder_diagnostics::collect(&registry, &app.presentation.blocked_portals)
        } else {
            door_occluder_diagnostics::DoorOccluderDiagnostics::default()
        }
    };
    Overlays {
        agent_geometry: agent_overlay_geometry,
        agent_labels: agent_overlay_labels,
        agent_rows,
        trigger_rows,
        trigger_labels: trigger_overlay_labels,
        door_occluders: door_occluder_diagnostics,
    }
}

/// Build the egui UI before `render_frame_indirect` so
/// the SH diagnostic overlay can push debug lines that
/// the frame's debug-line pass will pick up. Tessellated
/// paint jobs are stashed and consumed after the frame
/// by `render_debug_ui`; texture deltas queue on the
/// `DebugUi` so a frame that never presents carries them.
fn run_debug_ui(app: &mut App, overlays: &Overlays) -> DebugUiFrame {
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let mut out = None;
    // `debug_ui` is session-owned; reach it through the
    // already-held `session` borrow (the window is a disjoint
    // `app` field).
    if let (Some(debug_ui), Some(ws)) = (session.debug_ui.as_mut(), app.window_state.as_ref()) {
        let agent_label_state = renderer.agent_overlay_state();
        let paint_agent_labels = agent_label_state.enabled && agent_label_state.labels;
        let diagnostics_visible = debug_ui.is_visible();
        if diagnostics_visible || paint_agent_labels {
            let window = &ws.window;
            let raw_input = debug_ui.winit_state.take_egui_input(window);
            let timing_snapshot = renderer.frame_timing_snapshot().cloned();
            let cpu_timing_panel = app.cpu_timer.debug_panel();
            let panel_state = &mut debug_ui.panel_state;
            let sh_state = &mut debug_ui.sh_diagnostics_state;
            // The tab shows the level the player is in.
            let running = session.streaming.running();
            let sh_streaming_live = running
                .and_then(LevelStreaming::sh)
                .map(|streaming| streaming.live_diagnostics());
            let lightmap_streaming = running
                .and_then(LevelStreaming::lightmap)
                .map(|streaming| *streaming.live_diagnostics());
            // The tab edits a copy of the lead; a change is written
            // back after the UI runs.
            let reach_before = running.and_then(LevelStreaming::cell_demand).map(|stage| {
                render::StreamingReachLever {
                    lead_metres: stage.lead_metres(),
                    max_lead_metres: stage.max_lead_metres(),
                }
            });
            let mut reach = reach_before;
            // The play drain cap travels the same way.
            let drain_cap_before = session.streaming.drain_cap_lever();
            let mut drain_cap = drain_cap_before;
            let network_lag_before = session
                .net_endpoint
                .as_ref()
                .and_then(crate::network_diagnostics::lag_lever);
            let mut network_lag = network_lag_before;
            let ctx_clone = debug_ui.ctx.clone();
            let full_output = ctx_clone.run_ui(raw_input, |ui| {
                let ctx = ui.ctx();
                if paint_agent_labels {
                    agent_diagnostics::paint_agent_overlay_labels(ctx, &overlays.agent_labels);
                }
                if diagnostics_visible {
                    trigger_diagnostics::paint_trigger_overlay_labels(
                        ctx,
                        &overlays.trigger_labels,
                    );
                    render::debug_ui::draw_diagnostics_panel(
                        ctx,
                        panel_state,
                        sh_state,
                        renderer,
                        timing_snapshot.as_ref(),
                        cpu_timing_panel,
                        &overlays.agent_rows,
                        &overlays.trigger_rows,
                        &overlays.door_occluders.mover_rows,
                        &overlays.door_occluders.blocked_portal_ids,
                        sh_streaming_live,
                        &|| {
                            running
                                .and_then(LevelStreaming::sh)
                                .map(|sh| sh.mandatory_targets())
                        },
                        lightmap_streaming.as_ref().map(|diagnostics| {
                            render::debug_ui::LightmapStreamingTab { diagnostics }
                        }),
                        reach.as_mut(),
                        &mut drain_cap,
                        network_lag.as_mut(),
                    );
                }
            });
            if let Some(after) = reach
                && reach_before != Some(after)
                && let Some(stage) = session
                    .streaming
                    .running_mut()
                    .and_then(LevelStreaming::cell_demand_mut)
            {
                stage.set_lead_metres(after.lead_metres);
            }
            if drain_cap != drain_cap_before {
                session.streaming.apply_drain_cap_lever(&drain_cap);
                app.playback
                    .note_change(crate::playback::ChangeKind::DrainCap);
            }
            if let (Some(before), Some(after)) = (network_lag_before, network_lag)
                && let Some(endpoint) = session.net_endpoint.as_mut()
            {
                crate::network_diagnostics::apply_lag_lever(endpoint, &before, &after);
            }
            debug_ui
                .winit_state
                .handle_platform_output(window, full_output.platform_output);
            let paint_jobs = debug_ui
                .ctx
                .tessellate(full_output.shapes, full_output.pixels_per_point);
            debug_ui.pending_textures.push(full_output.textures_delta);
            out = Some((paint_jobs, window.scale_factor() as f32));
        }
    }
    out
}

fn emit_debug_lines(
    app: &mut App,
    script_ctx: &ScriptCtx,
    view: FrameView<'_>,
    agent_overlay_geometry: &[agent_diagnostics::AgentOverlayGeometry],
) {
    let visible_cells = &view.visible.visible_cells;
    let light_reachable_cell_mask = &view.visible.light_reachable_cell_mask;
    let render_eye_position = view.eye.camera.eye_position;
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    // Clear the debug-line buffer unconditionally each
    // frame so any producer starts fresh. This is the
    // single lifecycle owner of the buffer: it handles
    // early-returns in `render_frame_indirect`
    // (Timeout/Occluded/Outdated) and level unloads
    // cleanly, and keeps any future debug-line producer
    // from colliding with the SH diagnostic pass.
    renderer.clear_debug_lines();
    // Emit SH diagnostic debug lines now — after UI
    // mutated state, before `render_frame_indirect`
    // draws the debug-line pass.
    if let Some(world) = app.level.as_ref() {
        if let Some(debug_ui) = session.debug_ui.as_ref() {
            renderer.emit_sh_diagnostics(
                &debug_ui.sh_diagnostics_state,
                render_eye_position,
                world,
                light_reachable_cell_mask,
            );
        }
        let bvh_visible_cell_mask = drawable_visible_cell_mask(world.cell_count(), visible_cells);
        renderer.emit_bvh_overlay_diagnostics(bvh_visible_cell_mask.as_deref());
        renderer.emit_cell_overlay_diagnostics(world, visible_cells);
        renderer.emit_portal_overlay_diagnostics(world);
        render::blocking_volume_diagnostics::emit(
            renderer,
            &world.blocking_volumes,
            &mut app.blocking_volume_outlines,
        );
        if session
            .debug_ui
            .as_ref()
            .is_some_and(|debug_ui| debug_ui.is_visible())
        {
            door_occluder_diagnostics::emit_blocked_portal_geometry(
                renderer,
                world,
                &app.presentation.blocked_portals,
            );
        }
    }
    // Navmesh overlay: append region rectangles + portal
    // edges. No-op unless the `Alt+Shift+N` toggle is on
    // and the map carried a baked navmesh.
    if let Some(nav_graph) = app.nav_graph.as_ref() {
        render::nav_diagnostics::emit(renderer, nav_graph);
    }
    // Rotating-mover spin axes and orientation. The app owns the
    // registry read and line geometry; renderer only consumes the
    // established debug-line primitive.
    if session
        .debug_ui
        .as_ref()
        .is_some_and(|debug_ui| debug_ui.is_visible())
    {
        let registry = script_ctx.registry.borrow();
        mover_diagnostics::emit(renderer, &registry);
    }
    // All-agent path/velocity/destination overlay. The
    // registry was read once before egui; this emit pass
    // emits from owned plain geometry through renderer
    // debug-line surfaces.
    agent_diagnostics::emit_agent_overlay_geometry(renderer, agent_overlay_geometry);
    // Replicated-entity fallback wireframe: on a host or client,
    // draw capsules only for replicated entities that still lack
    // mesh presentation. Thin delegation — `netcode` collects
    // centers (registry read, no wgpu); the renderer owns the draw.
    // Gated up front on the Network tab's marker toggle (off by
    // default) so the registry walk and its Vec are skipped while
    // nothing would be drawn. No-op in single-player and once every
    // replicated entity here has materialized its descriptor mesh.
    if let Some(endpoint) = session.net_endpoint.as_ref()
        && renderer.remote_entity_markers_enabled()
    {
        let registry = script_ctx.registry.borrow();
        let centers = netcode::remote_entity_positions(endpoint, &registry);
        renderer.emit_remote_entity_markers(
            &centers,
            netcode::REMOTE_CAPSULE_RADIUS,
            netcode::REMOTE_CAPSULE_HALF_HEIGHT,
        );
    }
}
