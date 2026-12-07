// Spatial tab: cell visibility, locator trace, BVH cull, world/cell/portal overlays, camera cull.
// See: context/lib/rendering_pipeline.md §12

use super::super::BvhOverlayColorMode;
use super::super::BvhOverlayDepthMode;
use super::super::CameraCullPath;
use super::super::LocatorDiagnostics;
use super::super::Renderer;
use super::super::SpatialCellSetDiagnostics;
use super::super::WorldWireframeMode;
use super::DiagnosticsState;

fn cell_set_diagnostic_label(value: SpatialCellSetDiagnostics, empty_note: &str) -> String {
    match value {
        SpatialCellSetDiagnostics::DrawAll => "DrawAll".to_string(),
        SpatialCellSetDiagnostics::Cells { count } if count == 0 && !empty_note.is_empty() => {
            format!("0 ({empty_note})")
        }
        SpatialCellSetDiagnostics::Cells { count } => count.to_string(),
    }
}

fn locator_child_label(child: postretro_level_loader::CellLocatorChild) -> String {
    match child {
        postretro_level_loader::CellLocatorChild::Node(index) => format!("node {index}"),
        postretro_level_loader::CellLocatorChild::Cell(index) => format!("cell {index}"),
    }
}

fn locator_path_label(trace: &postretro_level_loader::CellLocatorTrace) -> String {
    if trace.steps.is_empty() {
        return format!("root {}", locator_child_label(trace.root));
    }

    let mut parts = Vec::with_capacity(trace.steps.len() + 1);
    parts.push(format!("root {}", locator_child_label(trace.root)));
    for step in &trace.steps {
        let side = match step.selected_side {
            postretro_level_loader::CellLocatorSide::Front => "front",
            postretro_level_loader::CellLocatorSide::Back => "back",
        };
        parts.push(format!(
            "node {} {side} ({:.3}) -> {}",
            step.node_index,
            step.signed_distance,
            locator_child_label(step.selected_child)
        ));
    }
    parts.join(" | ")
}

pub(super) fn draw_spatial_tab(
    ui: &mut egui::Ui,
    state: &mut DiagnosticsState,
    renderer: &mut Renderer,
) {
    egui::CollapsingHeader::new("Cell visibility")
        .default_open(true)
        .show(ui, |ui| {
            let diagnostics = renderer.spatial_diagnostics();
            egui::Grid::new("cell_visibility_diagnostics_grid")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    ui.label("Current cell");
                    ui.label(
                        diagnostics
                            .current_cell
                            .map(|cell| cell.to_string())
                            .unwrap_or_else(|| "No level".to_string()),
                    );
                    ui.end_row();

                    ui.label("Portal-reachable drawable cells");
                    ui.label(cell_set_diagnostic_label(
                        diagnostics.portal_drawable_cells,
                        "",
                    ));
                    ui.end_row();

                    ui.label("Fog-reachable cells");
                    ui.label(cell_set_diagnostic_label(
                        diagnostics.fog_reachable_cells,
                        "fallback/all active",
                    ));
                    ui.end_row();

                    match &diagnostics.locator {
                        LocatorDiagnostics::NoLevel => {
                            ui.label("Locator status");
                            ui.label("No level");
                            ui.end_row();
                        }
                        LocatorDiagnostics::Trace(trace) => {
                            ui.label("Locator status");
                            ui.label("OK");
                            ui.end_row();

                            ui.label("Locator result");
                            ui.label(format!("cell {}", trace.result_cell));
                            ui.end_row();

                            ui.label("Locator descent path");
                            ui.label(locator_path_label(trace));
                            ui.end_row();
                        }
                    }
                });
        });

    egui::CollapsingHeader::new("BVH cull baseline (full tree walk)")
        .default_open(true)
        .show(ui, |ui| {
            let Some(diagnostics) = renderer.visibility_diagnostics() else {
                ui.label("No BVH cull data loaded");
                return;
            };

            ui.label("Would-be tree-walk cost, regardless of the active cull path.");

            egui::Grid::new("visibility_diagnostics_grid")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    ui.label("BVH node visits");
                    ui.label(diagnostics.estimated_node_visits.to_string());
                    ui.end_row();

                    ui.label("BVH leaf tests");
                    ui.label(diagnostics.leaf_tests.to_string());
                    ui.end_row();

                    ui.label("Frustum rejects");
                    ui.label(diagnostics.frustum_rejects.to_string());
                    ui.end_row();

                    ui.label("Visible-cell rejects");
                    ui.label(diagnostics.visible_cell_rejects.to_string());
                    ui.end_row();

                    ui.label("Submitted BVH leaves");
                    ui.label(diagnostics.submitted_leaves.to_string());
                    ui.end_row();

                    ui.label("Submitted indices");
                    ui.label(diagnostics.submitted_index_count.to_string());
                    ui.end_row();

                    ui.label("Submitted bucket spans");
                    ui.label(diagnostics.submitted_bucket_spans.to_string());
                    ui.end_row();

                    ui.label("Frontier subtrees");
                    ui.label(diagnostics.frontier.frontier_subtrees.to_string());
                    ui.end_row();

                    ui.label("Frontier work");
                    ui.label(diagnostics.frontier.total_estimated_work.to_string());
                    ui.end_row();

                    ui.label("Max subtree work");
                    ui.label(diagnostics.frontier.max_subtree_work.to_string());
                    ui.end_row();

                    ui.label("Imbalance");
                    ui.label(format!("{:.2}x", diagnostics.frontier.imbalance_ratio));
                    ui.end_row();
                });
        });

    egui::CollapsingHeader::new("World triangle wireframe")
        .default_open(true)
        .show(ui, |ui| {
            let prev_mode = state.spatial_wireframe_mode;
            egui::ComboBox::from_label("Mode")
                .selected_text(state.spatial_wireframe_mode.label())
                .show_ui(ui, |ui| {
                    for mode in WorldWireframeMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.spatial_wireframe_mode, mode, mode.label());
                    }
                });
            if state.spatial_wireframe_mode != prev_mode {
                renderer.set_world_wireframe_mode(state.spatial_wireframe_mode);
            }
        });

    egui::CollapsingHeader::new("Cell bounds")
        .default_open(true)
        .show(ui, |ui| {
            if ui
                .checkbox(&mut state.cell_overlay_visible, "Show runtime cell bounds")
                .changed()
            {
                renderer.set_cell_overlay_visible(state.cell_overlay_visible);
            }

            let prev_depth_mode = state.cell_depth_mode;
            egui::ComboBox::from_label("Cell depth")
                .selected_text(state.cell_depth_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayDepthMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.cell_depth_mode, mode, mode.label());
                    }
                });
            if state.cell_depth_mode != prev_depth_mode {
                renderer.set_cell_overlay_depth_mode(state.cell_depth_mode);
            }

            ui.label("Visible: green, hidden: blue, DrawAll fallback: amber");
        });

    egui::CollapsingHeader::new("Portals")
        .default_open(true)
        .show(ui, |ui| {
            if ui
                .checkbox(&mut state.portal_overlay_visible, "Show portal edges")
                .changed()
            {
                renderer.set_portal_overlay_visible(state.portal_overlay_visible);
            }

            let prev_depth_mode = state.portal_depth_mode;
            egui::ComboBox::from_label("Portal depth")
                .selected_text(state.portal_depth_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayDepthMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.portal_depth_mode, mode, mode.label());
                    }
                });
            if state.portal_depth_mode != prev_depth_mode {
                renderer.set_portal_overlay_depth_mode(state.portal_depth_mode);
            }
        });

    egui::CollapsingHeader::new("BVH leaf AABBs")
        .default_open(true)
        .show(ui, |ui| {
            if ui
                .checkbox(
                    &mut state.bvh_overlay_visible,
                    "Show compiled BVH leaf boxes",
                )
                .changed()
            {
                renderer.set_bvh_overlay_visible(state.bvh_overlay_visible);
            }

            let prev_color_mode = state.bvh_color_mode;
            egui::ComboBox::from_label("Color")
                .selected_text(state.bvh_color_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayColorMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.bvh_color_mode, mode, mode.label());
                    }
                });
            if state.bvh_color_mode != prev_color_mode {
                renderer.set_bvh_overlay_color_mode(state.bvh_color_mode);
            }

            let prev_depth_mode = state.bvh_depth_mode;
            egui::ComboBox::from_label("Depth")
                .selected_text(state.bvh_depth_mode.label())
                .show_ui(ui, |ui| {
                    for mode in BvhOverlayDepthMode::ALL_VARIANTS {
                        ui.selectable_value(&mut state.bvh_depth_mode, mode, mode.label());
                    }
                });
            if state.bvh_depth_mode != prev_depth_mode {
                renderer.set_bvh_overlay_depth_mode(state.bvh_depth_mode);
            }

            ui.separator();

            ui.label("Max boxes");
            let mut max_boxes = state.bvh_budget.max_boxes as u32;
            if ui
                .add(egui::Slider::new(&mut max_boxes, 1_u32..=4096))
                .changed()
            {
                state.bvh_budget.max_boxes = max_boxes as usize;
                renderer.set_bvh_overlay_budget(state.bvh_budget);
            }

            ui.label("Stride sampling");
            let mut stride = state.bvh_budget.stride as u32;
            if ui.add(egui::Slider::new(&mut stride, 1_u32..=64)).changed() {
                state.bvh_budget.stride = stride as usize;
                renderer.set_bvh_overlay_budget(state.bvh_budget);
            }

            if ui
                .checkbox(
                    &mut state.bvh_budget.visible_cells_only,
                    "Visible cells only",
                )
                .changed()
            {
                renderer.set_bvh_overlay_budget(state.bvh_budget);
            }
        });

    egui::CollapsingHeader::new("Camera cull")
        .default_open(true)
        .show(ui, |ui| {
            let diag = renderer.camera_cull_diagnostics();
            let (path_label, candidate_label) = match diag.path {
                CameraCullPath::Candidate { candidate_leaves } => {
                    ("Candidate (visible-cell)", candidate_leaves.to_string())
                }
                CameraCullPath::TreeWalk => ("Tree walk (whole BVH)", "n/a".to_string()),
            };
            ui.label(format!("Path: {path_label}"));
            ui.label(format!("Candidate BVH leaves: {candidate_label}"));
            ui.label(format!("Total BVH leaves: {}", diag.total_leaves));
            ui.label(format!("Submitted BVH leaves: {}", diag.submitted_leaves));
            // Candidate vs total exposes future indirect-compaction headroom.
            if let Some(candidates) = diag.candidate_leaves()
                && diag.total_leaves > 0
            {
                let pct = 100.0 * candidates as f32 / diag.total_leaves as f32;
                ui.label(format!("Candidate / total: {pct:.1}%"));
            }
        });
}
