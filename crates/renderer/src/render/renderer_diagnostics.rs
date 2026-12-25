// Owns renderer diagnostics queries and dev-tools overlay emission.
// Governing context: context/lib/rendering_pipeline.md

use super::*;

#[cfg(any(feature = "dev-tools", test))]
fn stable_bvh_cell_color(cell_id: u32) -> [u8; 4] {
    const PALETTE: [[u8; 4]; 12] = [
        [244, 114, 182, 255],
        [96, 165, 250, 255],
        [52, 211, 153, 255],
        [251, 191, 36, 255],
        [167, 139, 250, 255],
        [248, 113, 113, 255],
        [45, 212, 191, 255],
        [250, 204, 21, 255],
        [129, 140, 248, 255],
        [74, 222, 128, 255],
        [251, 146, 60, 255],
        [56, 189, 248, 255],
    ];

    PALETTE[(cell_id as usize) % PALETTE.len()]
}

#[cfg(any(feature = "dev-tools", test))]
fn bvh_overlay_color(
    leaf: &postretro_render_data::geometry::BvhLeaf,
    color_mode: BvhOverlayColorMode,
) -> [u8; 4] {
    match color_mode {
        BvhOverlayColorMode::CellId => stable_bvh_cell_color(leaf.cell_id),
    }
}

#[cfg(any(feature = "dev-tools", test))]
fn bvh_leaf_aabb(leaf: &postretro_render_data::geometry::BvhLeaf) -> (Vec3, Vec3) {
    (
        Vec3::from_array(leaf.aabb_min),
        Vec3::from_array(leaf.aabb_max),
    )
}

#[cfg(any(feature = "dev-tools", test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CellOverlayKind {
    DrawableVisible,
    DrawableHidden,
    DrawableDrawAllFallback,
    Empty,
}

#[cfg(any(feature = "dev-tools", test))]
const COLOR_CELL_VISIBLE: [u8; 4] = [56, 230, 92, 230];
#[cfg(any(feature = "dev-tools", test))]
const COLOR_CELL_HIDDEN: [u8; 4] = [64, 156, 255, 170];
#[cfg(any(feature = "dev-tools", test))]
const COLOR_CELL_DRAW_ALL_FALLBACK: [u8; 4] = [255, 190, 72, 230];
#[cfg(any(feature = "dev-tools", test))]
const COLOR_CELL_EMPTY: [u8; 4] = [170, 180, 190, 90];
#[cfg(feature = "dev-tools")]
const COLOR_PORTAL_EDGE: [u8; 4] = [255, 214, 92, 255];

#[cfg(any(feature = "dev-tools", test))]
fn cell_overlay_kind(
    cell_index: usize,
    cell: &postretro_level_loader::CellData,
    visible_cells: &postretro_visibility::VisibleCells,
) -> Option<CellOverlayKind> {
    if cell.is_solid {
        return None;
    }

    if !cell.is_drawable {
        return Some(CellOverlayKind::Empty);
    }

    match visible_cells {
        postretro_visibility::VisibleCells::Culled(cells) => {
            if cells.contains(&(cell_index as u32)) {
                Some(CellOverlayKind::DrawableVisible)
            } else {
                Some(CellOverlayKind::DrawableHidden)
            }
        }
        postretro_visibility::VisibleCells::DrawAll => {
            Some(CellOverlayKind::DrawableDrawAllFallback)
        }
    }
}

#[cfg(any(feature = "dev-tools", test))]
fn cell_overlay_color(
    cell_index: usize,
    cell: &postretro_level_loader::CellData,
    visible_cells: &postretro_visibility::VisibleCells,
) -> Option<[u8; 4]> {
    match cell_overlay_kind(cell_index, cell, visible_cells)? {
        CellOverlayKind::DrawableVisible => Some(COLOR_CELL_VISIBLE),
        CellOverlayKind::DrawableHidden => Some(COLOR_CELL_HIDDEN),
        CellOverlayKind::DrawableDrawAllFallback => Some(COLOR_CELL_DRAW_ALL_FALLBACK),
        CellOverlayKind::Empty => Some(COLOR_CELL_EMPTY),
    }
}

#[cfg(any(feature = "dev-tools", test))]
fn portal_edges(portal: &postretro_level_loader::PortalData) -> Vec<(Vec3, Vec3)> {
    if portal.polygon.len() < 2 {
        return Vec::new();
    }

    let mut edges = Vec::with_capacity(portal.polygon.len());
    for i in 0..portal.polygon.len() {
        let start = portal.polygon[i];
        let end = portal.polygon[(i + 1) % portal.polygon.len()];
        edges.push((start, end));
    }
    edges
}

#[cfg(any(feature = "dev-tools", test))]
pub(crate) fn select_bvh_overlay_leaf_indices(
    leaves: &[postretro_render_data::geometry::BvhLeaf],
    budget: BvhOverlayBudget,
    visible_cells: Option<&[bool]>,
) -> Vec<usize> {
    let budget = budget.sanitized();
    if budget.max_boxes == 0 {
        return Vec::new();
    }

    leaves
        .iter()
        .enumerate()
        .filter(|(leaf_index, leaf)| {
            if leaf_index % budget.stride != 0 {
                return false;
            }
            if !budget.visible_cells_only {
                return true;
            }
            visible_cells
                .map(|cells| cells.get(leaf.cell_id as usize).copied().unwrap_or(false))
                .unwrap_or(true)
        })
        .map(|(leaf_index, _)| leaf_index)
        .take(budget.max_boxes)
        .collect()
}

#[cfg(feature = "dev-tools")]
pub(super) fn emit_bvh_overlay(
    leaves: &[postretro_render_data::geometry::BvhLeaf],
    state: BvhOverlayState,
    visible_cells: Option<&[bool]>,
    lines: &mut super::debug_lines::DebugLineRenderer,
) {
    if !state.visible || leaves.is_empty() {
        return;
    }

    let selected_leaf_indices =
        select_bvh_overlay_leaf_indices(leaves, state.budget, visible_cells);
    for leaf_index in selected_leaf_indices {
        let Some(leaf) = leaves.get(leaf_index) else {
            continue;
        };
        let (min, max) = bvh_leaf_aabb(leaf);
        let color = bvh_overlay_color(leaf, state.color_mode);
        match state.depth_mode {
            BvhOverlayDepthMode::DepthTested => lines.push_aabb(min, max, color),
            BvhOverlayDepthMode::XRayAlwaysOnTop => lines.push_aabb_overlay(min, max, color),
        }
    }
}

#[cfg(feature = "dev-tools")]
pub(super) fn emit_cell_overlay(
    world: &postretro_level_loader::LevelWorld,
    visible_cells: &postretro_visibility::VisibleCells,
    state: CellOverlayState,
    lines: &mut super::debug_lines::DebugLineRenderer,
) {
    if !state.visible || world.cells.is_empty() {
        return;
    }

    for (cell_index, cell) in world.cells.iter().enumerate() {
        let Some(color) = cell_overlay_color(cell_index, cell, visible_cells) else {
            continue;
        };
        match state.depth_mode {
            BvhOverlayDepthMode::DepthTested => {
                lines.push_aabb(cell.bounds_min, cell.bounds_max, color);
            }
            BvhOverlayDepthMode::XRayAlwaysOnTop => {
                lines.push_aabb_overlay(cell.bounds_min, cell.bounds_max, color);
            }
        }
    }
}

#[cfg(feature = "dev-tools")]
pub(super) fn emit_portal_overlay(
    world: &postretro_level_loader::LevelWorld,
    state: PortalOverlayState,
    lines: &mut super::debug_lines::DebugLineRenderer,
) {
    if !state.visible || world.portals.is_empty() {
        return;
    }

    for portal in &world.portals {
        for (start, end) in portal_edges(portal) {
            match state.depth_mode {
                BvhOverlayDepthMode::DepthTested => {
                    lines.push_line(start, end, COLOR_PORTAL_EDGE);
                }
                BvhOverlayDepthMode::XRayAlwaysOnTop => {
                    lines.push_line_overlay(start, end, COLOR_PORTAL_EDGE);
                }
            }
        }
    }
}

impl Renderer {
    /// The full tree-walk cull-cost baseline computed from this frame's
    /// pre-UI visibility, independent of the active GPU cull path. `None` when
    /// no cull pipeline is loaded.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn visibility_diagnostics(&self) -> Option<crate::compute_cull::BvhCullDiagnostics> {
        self.full().bvh_cull_diagnostics
    }

    /// `true` when the loaded map carries SH data the diagnostic overlay can
    /// draw — either a whole-loaded baked SH volume or an active streaming
    /// session. The diagnostic panel queries this to render either live
    /// controls or a disabled-state label.
    #[cfg(feature = "dev-tools")]
    pub fn has_sh_volume(&self) -> bool {
        self.full()
            .level
            .as_ref()
            .is_some_and(|level| level.sh_volume_resources.present || level.sh_streaming.is_some())
    }

    /// `true` while a streamed SH residency session is active. Gates
    /// `sh_diagnostics::MarkerMode::Residency`, which colors markers from the
    /// renderer's own residency mirrors and has no meaning without one.
    #[cfg(feature = "dev-tools")]
    pub fn sh_streaming_active(&self) -> bool {
        self.full()
            .level
            .as_ref()
            .is_some_and(|level| level.sh_streaming.is_some())
    }

    /// `true` when the loaded map carries a baked SDF static-occluder atlas.
    /// The SDF shadow pass gates its dispatch on this; the SDF visibility
    /// applies to the per-light `sdf`-tagged diffuse/specular forward loops,
    /// not to `lm_irr`. Legacy PRLs report `false` and the renderer degrades
    /// cleanly to `main`-equivalent lighting.
    #[allow(dead_code)]
    pub fn has_sdf_atlas(&self) -> bool {
        self.full()
            .level
            .as_ref()
            .is_some_and(|level| level.sdf_atlas_resources.present)
    }

    /// Lightmap bake mode, recorded from the id-22 header. The compiler
    /// writes only `Shadowed` (visibility baked in). `Unshadowed` is not
    /// honoured: the forward pass never multiplies SDF visibility into the
    /// static term, so it renders as the baked irradiance with no shadow
    /// term. A public diagnostic accessor; the forward pass does not consume it.
    pub fn lightmap_mode(&self) -> postretro_level_loader::LightmapMode {
        // `Shadowed` when no level is installed.
        self.full()
            .level
            .as_ref()
            .map_or(postretro_level_loader::LightmapMode::Shadowed, |level| {
                level.lightmap_mode
            })
    }

    /// Per-animated-light delta-volume metadata for the SH diagnostic overlay.
    /// Empty when the map has no delta SH volumes.
    #[cfg(feature = "dev-tools")]
    pub fn sh_delta_volumes(&self) -> &[sh_volume::DeltaVolumeMeta] {
        self.full()
            .level
            .as_ref()
            .map_or(&[], |level| level.sh_delta_volumes_meta.as_slice())
    }

    /// Emits SH diagnostic line segments into the renderer's per-frame debug-line
    /// buffer. Called from the frame loop between egui UI build and
    /// `render_frame_indirect`. The caller is responsible for clearing the
    /// debug-line buffer before this call (via `clear_debug_lines`) so the
    /// emit path stays purely additive and other debug-line producers can
    /// coexist; this also keeps the buffer bounded across early-return frames
    /// (Timeout/Occluded/Outdated) where `render_frame_indirect` skips its
    /// debug-line render pass.
    ///
    /// `visible_cell_mask` is the same portal-reachable cell mask passed to
    /// `render_frame_indirect`; the cells overlay colors each marker by the
    /// frame-visibility of the cell its center sits in.
    #[cfg(feature = "dev-tools")]
    pub fn emit_sh_diagnostics(
        &mut self,
        state: &sh_diagnostics::ShDiagnosticsState,
        camera_pos: Vec3,
        world: &postretro_level_loader::LevelWorld,
        visible_cell_mask: &[bool],
    ) {
        // Drive the live atlas readback only while the irradiance overlay is
        // actually drawn — every other frame it costs nothing.
        let full = self.full_mut();
        let Some(level) = full.level.as_mut() else {
            return;
        };
        let want_live_irradiance = state.show_markers
            && state.marker_mode == sh_diagnostics::MarkerMode::Irradiance
            && state.cell_radius > 0.0
            && level.sh_volume_resources.present;
        level.sh_probe_readback.set_wanted(want_live_irradiance);
        if let Some(streaming) = level.sh_streaming.as_mut() {
            streaming.set_probe_overlay(
                state.show_markers
                    && state.marker_mode == sh_diagnostics::MarkerMode::Irradiance
                    && state.cell_radius > 0.0,
                camera_pos,
                state.cell_radius,
            );
        }

        sh_diagnostics::emit(
            state,
            &level.sh_volume_resources,
            level.sh_streaming.as_ref(),
            &level.sh_delta_volumes_meta,
            camera_pos,
            world,
            visible_cell_mask,
            &mut full.debug_lines,
        );
    }

    /// Push one depth-tested diagnostic line segment into the per-frame
    /// debug-line buffer. Unconditional: the segment handed in is always
    /// buffered. Binary-side diagnostics translate their domain data into plain
    /// segments so renderer APIs do not name game/nav types, and gate their own
    /// emission (e.g. via `nav_overlay_enabled`) before calling.
    #[cfg(feature = "dev-tools")]
    pub fn push_debug_line(&mut self, start: Vec3, end: Vec3, color: [u8; 4]) {
        self.full_mut().debug_lines.push_line(start, end, color);
    }

    /// Push one always-on-top diagnostic line segment. Unconditional and kept
    /// graph-agnostic for the same reasons as `push_debug_line`.
    #[cfg(feature = "dev-tools")]
    pub fn push_debug_line_overlay(&mut self, start: Vec3, end: Vec3, color: [u8; 4]) {
        self.full_mut()
            .debug_lines
            .push_line_overlay(start, end, color);
    }

    /// Emit agent path/corridor diagnostic debug lines: the corridor from the
    /// agent's `position` through its remaining funnel waypoints (from `cursor`),
    /// plus a per-waypoint cross marker sized to the capsule `radius`. The
    /// caller gates this with the agent overlay/layer flags, independent of the
    /// navmesh region/portal overlay toggle. Must run after `clear_debug_lines`
    /// and before the frame's debug-line pass so the path shares the same
    /// per-frame debug-line lifecycle as other overlay emitters.
    ///
    /// Keeps all wgpu renderer-side (Renderer-owns-GPU): the call site hands in
    /// plain agent geometry, never a debug-line / wgpu handle.
    #[cfg(feature = "dev-tools")]
    pub fn emit_agent_path_overlay(
        &mut self,
        position: Vec3,
        path: &[Vec3],
        cursor: usize,
        radius: f32,
    ) {
        const COLOR_AGENT_PATH: [u8; 4] = [120, 255, 120, 255];
        const COLOR_AGENT_WAYPOINT: [u8; 4] = [255, 120, 220, 255];

        let remaining = path.get(cursor..).unwrap_or(&[]);
        if remaining.is_empty() {
            return;
        }

        let mut prev = position;
        for &waypoint in remaining {
            self.full_mut()
                .debug_lines
                .push_line(prev, waypoint, COLOR_AGENT_PATH);
            prev = waypoint;
        }

        let arm = radius.max(0.05);
        for &waypoint in remaining {
            self.full_mut().debug_lines.push_line(
                waypoint - Vec3::new(arm, 0.0, 0.0),
                waypoint + Vec3::new(arm, 0.0, 0.0),
                COLOR_AGENT_WAYPOINT,
            );
            self.full_mut().debug_lines.push_line(
                waypoint - Vec3::new(0.0, 0.0, arm),
                waypoint + Vec3::new(0.0, 0.0, arm),
                COLOR_AGENT_WAYPOINT,
            );
            self.full_mut().debug_lines.push_line(
                waypoint - Vec3::new(0.0, arm, 0.0),
                waypoint + Vec3::new(0.0, arm, 0.0),
                COLOR_AGENT_WAYPOINT,
            );
        }
    }

    /// Draw an "ugly-but-honest" wireframe capsule at each replicated remote
    /// entity position (M15 Phase 1 netcode visibility aid). `centers` are the
    /// `Transform.position`s of meshless replicated entities collected on a
    /// host or client by `netcode::remote_entity_positions`; `radius`/
    /// `half_height` size the capsule to the standing player volume. Cyan so it
    /// reads clearly against the world. No-op when `centers` is empty
    /// (single-player), and while the Network-tab toggle is off (the default).
    ///
    /// Routed through the **overlay (always-on-top)** debug-line path
    /// (`push_capsule_overlay`), NOT the depth-tested `push_capsule`: the marker's
    /// whole job is "where is the other player," so it must stay visible when the
    /// remote pawn moves behind world geometry. The depth-tested path culls the
    /// capsule's fragments against the opaque world depth buffer, which made the
    /// capsule vanish whenever a wall came between the client camera and the host
    /// pawn — the "gets lost after moving around" symptom.
    ///
    /// Renderer-owns-GPU: the call site hands in plain `Vec3` positions and
    /// capsule dims — never a debug-line / wgpu handle. Must run after
    /// `clear_debug_lines` and before the frame's debug-line pass, mirroring the
    /// other per-frame overlay emitters.
    #[cfg(feature = "dev-tools")]
    pub fn emit_remote_entity_markers(&mut self, centers: &[Vec3], radius: f32, half_height: f32) {
        const REMOTE_ENTITY_COLOR: [u8; 4] = [0, 255, 255, 255]; // cyan
        if !self.full().show_remote_entity_markers {
            return;
        }
        let debug_lines = &mut self.full_mut().debug_lines;
        for &center in centers {
            debug_lines.push_capsule_overlay(center, radius, half_height, REMOTE_ENTITY_COLOR);
        }
    }

    /// `true` when the Network tab's remote-entity capsule markers are on. Lets
    /// the caller skip collecting marker centers while the toggle is off.
    #[cfg(feature = "dev-tools")]
    pub fn remote_entity_markers_enabled(&self) -> bool {
        self.full().show_remote_entity_markers
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_remote_entity_markers_enabled(&mut self, enabled: bool) {
        self.full_mut().show_remote_entity_markers = enabled;
    }

    /// `true` when the navmesh overlay is toggled on (`Alt+Shift+N`). Lets a
    /// diagnostics caller gate its own per-frame segment emission once, up
    /// front, instead of building segments the renderer would drop.
    #[cfg(feature = "dev-tools")]
    pub fn nav_overlay_enabled(&self) -> bool {
        self.full().show_navmesh
    }

    /// `true` when the blocking-volume overlay is toggled on (`Alt+Shift+B`).
    #[cfg(feature = "dev-tools")]
    pub fn blocking_volume_overlay_enabled(&self) -> bool {
        self.full().show_blocking_volumes
    }

    #[cfg(feature = "dev-tools")]
    pub fn agent_overlay_state(&self) -> AgentOverlayState {
        self.full().agent_overlay
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_agent_overlay_paths_enabled(&mut self, enabled: bool) {
        self.full_mut().agent_overlay.paths = enabled;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_agent_overlay_velocities_enabled(&mut self, enabled: bool) {
        self.full_mut().agent_overlay.velocities = enabled;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_agent_overlay_destinations_enabled(&mut self, enabled: bool) {
        self.full_mut().agent_overlay.destinations = enabled;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_agent_overlay_labels_enabled(&mut self, enabled: bool) {
        self.full_mut().agent_overlay.labels = enabled;
    }

    /// Flip the all-agent movement overlay on/off. Bound to `Alt+Shift+A`.
    #[cfg(feature = "dev-tools")]
    pub fn toggle_agent_overlay(&mut self) -> bool {
        let full = self.full_mut();
        full.agent_overlay.enabled = !full.agent_overlay.enabled;
        log::info!(
            "[Renderer] Agent overlay: {}",
            if full.agent_overlay.enabled {
                "on"
            } else {
                "off"
            },
        );
        full.agent_overlay.enabled
    }

    /// Flip the navmesh overlay on/off. Bound to `Alt+Shift+N`.
    #[cfg(feature = "dev-tools")]
    pub fn toggle_navmesh_overlay(&mut self) -> bool {
        let full = self.full_mut();
        full.show_navmesh = !full.show_navmesh;
        log::info!(
            "[Renderer] Navmesh overlay: {}",
            if full.show_navmesh { "on" } else { "off" },
        );
        full.show_navmesh
    }

    /// Flip the blocking-volume overlay on/off. Bound to `Alt+Shift+B`.
    #[cfg(feature = "dev-tools")]
    pub fn toggle_blocking_volume_overlay(&mut self) -> bool {
        let full = self.full_mut();
        full.show_blocking_volumes = !full.show_blocking_volumes;
        log::info!(
            "[Renderer] Blocking-volume overlay: {}",
            if full.show_blocking_volumes {
                "on"
            } else {
                "off"
            },
        );
        full.show_blocking_volumes
    }

    pub fn toggle_wireframe(&mut self) -> bool {
        let next_mode = if self.full().world_wireframe_mode
            == WorldWireframeMode::CullStatusTrianglesAlwaysOnTop
        {
            WorldWireframeMode::Off
        } else {
            WorldWireframeMode::CullStatusTrianglesAlwaysOnTop
        };
        self.set_world_wireframe_mode(next_mode);
        log::info!(
            "[Renderer] Wireframe overlay: {}",
            self.full().world_wireframe_mode.label(),
        );
        self.full().wireframe_enabled
    }

    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub fn world_wireframe_mode(&self) -> WorldWireframeMode {
        self.full().world_wireframe_mode
    }

    pub fn set_world_wireframe_mode(&mut self, mode: WorldWireframeMode) {
        let full = self.full_mut();
        full.world_wireframe_mode = mode;
        full.wireframe_enabled = mode != WorldWireframeMode::Off;
    }

    #[cfg(feature = "dev-tools")]
    pub fn bvh_overlay_state(&self) -> BvhOverlayState {
        self.full().bvh_overlay
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_bvh_overlay_visible(&mut self, visible: bool) {
        self.full_mut().bvh_overlay.visible = visible;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_bvh_overlay_color_mode(&mut self, mode: BvhOverlayColorMode) {
        self.full_mut().bvh_overlay.color_mode = mode;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_bvh_overlay_depth_mode(&mut self, mode: BvhOverlayDepthMode) {
        self.full_mut().bvh_overlay.depth_mode = mode;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_bvh_overlay_budget(&mut self, budget: BvhOverlayBudget) {
        self.full_mut().bvh_overlay.budget = budget.sanitized();
    }

    #[cfg(feature = "dev-tools")]
    pub fn cell_overlay_state(&self) -> CellOverlayState {
        self.full().cell_overlay
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_cell_overlay_visible(&mut self, visible: bool) {
        self.full_mut().cell_overlay.visible = visible;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_cell_overlay_depth_mode(&mut self, mode: BvhOverlayDepthMode) {
        self.full_mut().cell_overlay.depth_mode = mode;
    }

    /// Current frame's camera-cull diagnostics: which path runs (candidate vs
    /// tree walk), candidate/total/submitted BVH leaf counts. Surfaced in the
    /// Spatial diagnostics tab. Diagnostic only.
    #[cfg(feature = "dev-tools")]
    pub fn camera_cull_diagnostics(&self) -> CameraCullDiagnostics {
        self.full().camera_cull_diagnostics
    }

    /// Publish this frame's CPU-side cell visibility and locator diagnostics.
    /// Called after visibility determination, before the debug UI renders.
    #[cfg(feature = "dev-tools")]
    pub fn set_spatial_diagnostics(&mut self, diagnostics: SpatialDiagnostics) {
        self.full_mut().spatial_diagnostics = diagnostics;
    }

    /// Last published cell visibility and locator diagnostics for the Spatial tab.
    #[cfg(feature = "dev-tools")]
    pub fn spatial_diagnostics(&self) -> &SpatialDiagnostics {
        &self.full().spatial_diagnostics
    }

    #[cfg(feature = "dev-tools")]
    pub fn portal_overlay_state(&self) -> PortalOverlayState {
        self.full().portal_overlay
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_portal_overlay_visible(&mut self, visible: bool) {
        self.full_mut().portal_overlay.visible = visible;
    }

    #[cfg(feature = "dev-tools")]
    pub fn set_portal_overlay_depth_mode(&mut self, mode: BvhOverlayDepthMode) {
        self.full_mut().portal_overlay.depth_mode = mode;
    }

    #[cfg(feature = "dev-tools")]
    #[allow(dead_code)]
    pub fn bvh_overlay_leaf_indices(&self, visible_cells: Option<&[bool]>) -> Vec<usize> {
        let full = self.full();
        let Some(level) = full.level.as_ref() else {
            return Vec::new();
        };
        if !full.bvh_overlay.visible {
            return Vec::new();
        }
        select_bvh_overlay_leaf_indices(&level.bvh_leaves, full.bvh_overlay.budget, visible_cells)
    }

    /// Emit compiled BVH leaf AABBs into the per-frame debug-line buffer.
    /// The caller must clear debug lines before this method and call it before
    /// `render_frame_indirect`, matching the SH/nav diagnostic emitters. This
    /// intentionally uses only renderer-owned CPU copies of the loaded BVH
    /// leaves; it does not read back GPU cull status.
    #[cfg(feature = "dev-tools")]
    pub fn emit_bvh_overlay_diagnostics(&mut self, visible_cells: Option<&[bool]>) {
        let full = self.full_mut();
        let Some(level) = full.level.as_mut() else {
            return;
        };
        emit_bvh_overlay(
            &level.bvh_leaves,
            full.bvh_overlay,
            visible_cells,
            &mut full.debug_lines,
        );
    }

    /// Emit runtime cell bounds colored from the current frame's drawable
    /// `VisibleCells`. This intentionally ignores fog/light reachable masks:
    /// `Culled` is the drawable visible set (a conservative superset of true
    /// visibility, `rendering_pipeline.md` §2), and `DrawAll` uses a distinct
    /// fallback color so it does not read as a successful portal traversal.
    #[cfg(feature = "dev-tools")]
    pub fn emit_cell_overlay_diagnostics(
        &mut self,
        world: &postretro_level_loader::LevelWorld,
        visible_cells: &postretro_visibility::VisibleCells,
    ) {
        let full = self.full_mut();
        emit_cell_overlay(
            world,
            visible_cells,
            full.cell_overlay,
            &mut full.debug_lines,
        );
    }

    /// Emit decoded PRL portal polygon edges into the per-frame debug-line
    /// buffer. Consumes only `LevelWorld` CPU data.
    #[cfg(feature = "dev-tools")]
    pub fn emit_portal_overlay_diagnostics(&mut self, world: &postretro_level_loader::LevelWorld) {
        let full = self.full_mut();
        emit_portal_overlay(world, full.portal_overlay, &mut full.debug_lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Network-tab toggle gates the remote-entity capsules: a fresh
    /// renderer draws none, turning the toggle on routes them to the
    /// always-on-top stream, and turning it off again stops them.
    #[cfg(feature = "dev-tools")]
    #[test]
    fn remote_entity_markers_draw_only_while_toggle_is_on() {
        let Some(mut renderer) = super::super::gpu_test_harness::offscreen_renderer_or_skip(
            "remote_entity_markers_draw_only_while_toggle_is_on",
            8,
            8,
        ) else {
            return;
        };
        renderer
            .ensure_full_ready()
            .expect("full renderer init succeeds on an adapter that built the renderer");
        let centers = [Vec3::new(0.0, 1.0, 0.0), Vec3::new(4.0, 1.0, -2.0)];
        let overlay = |renderer: &Renderer| renderer.full().debug_lines.overlay_segment_count();

        assert!(!renderer.remote_entity_markers_enabled(), "off by default");
        renderer.emit_remote_entity_markers(&centers, 0.4, 0.8);
        assert_eq!(overlay(&renderer), 0, "toggle off draws nothing");

        renderer.set_remote_entity_markers_enabled(true);
        renderer.emit_remote_entity_markers(&centers, 0.4, 0.8);
        assert!(overlay(&renderer) > 0, "toggle on draws the capsules");
        assert_eq!(
            renderer.full().debug_lines.segment_count(),
            0,
            "markers ride the always-on-top stream, never the depth-tested one"
        );

        renderer.full_mut().debug_lines.clear();
        renderer.set_remote_entity_markers_enabled(false);
        renderer.emit_remote_entity_markers(&centers, 0.4, 0.8);
        assert_eq!(overlay(&renderer), 0, "toggle back off draws nothing");
    }

    fn leaf(cell_id: u32) -> postretro_render_data::geometry::BvhLeaf {
        postretro_render_data::geometry::BvhLeaf {
            aabb_min: [0.0, 0.0, 0.0],
            material_bucket_id: 0,
            aabb_max: [1.0, 1.0, 1.0],
            index_offset: 0,
            index_count: 0,
            cell_id,
            chunk_range_start: 0,
            chunk_range_count: 0,
        }
    }

    fn cell(is_solid: bool, face_count: u32) -> postretro_level_loader::CellData {
        postretro_level_loader::CellData {
            bounds_min: Vec3::ZERO,
            bounds_max: Vec3::ONE,
            face_start: 0,
            face_count,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid,
            is_exterior: false,
            is_drawable: !is_solid && face_count > 0,
        }
    }

    #[test]
    fn bvh_overlay_selection_applies_stride_before_budget() {
        let leaves = [leaf(0), leaf(0), leaf(0), leaf(0), leaf(0), leaf(0)];
        let budget = BvhOverlayBudget {
            max_boxes: 2,
            stride: 2,
            visible_cells_only: false,
        };

        assert_eq!(
            select_bvh_overlay_leaf_indices(&leaves, budget, None),
            vec![0, 2],
        );
    }

    #[test]
    fn bvh_overlay_selection_filters_visible_cells_deterministically() {
        let leaves = [leaf(0), leaf(1), leaf(2), leaf(1), leaf(3)];
        let visible_cells = [false, true, false, true];
        let budget = BvhOverlayBudget {
            max_boxes: 8,
            stride: 1,
            visible_cells_only: true,
        };

        assert_eq!(
            select_bvh_overlay_leaf_indices(&leaves, budget, Some(&visible_cells)),
            vec![1, 3, 4],
        );
    }

    #[test]
    fn bvh_overlay_selection_treats_missing_mask_as_draw_all() {
        let leaves = [leaf(0), leaf(1), leaf(2)];
        let budget = BvhOverlayBudget {
            max_boxes: 8,
            stride: 1,
            visible_cells_only: true,
        };

        assert_eq!(
            select_bvh_overlay_leaf_indices(&leaves, budget, None),
            vec![0, 1, 2],
        );
    }

    #[test]
    fn bvh_overlay_budget_sanitizes_zero_stride() {
        let budget = BvhOverlayBudget {
            max_boxes: 3,
            stride: 0,
            visible_cells_only: false,
        };

        assert_eq!(budget.sanitized().stride, 1);
    }

    #[test]
    fn bvh_overlay_color_is_stable_by_cell_id() {
        let first = leaf(7);
        let second = leaf(7);
        let different = leaf(8);

        assert_eq!(
            bvh_overlay_color(&first, BvhOverlayColorMode::CellId),
            bvh_overlay_color(&second, BvhOverlayColorMode::CellId),
        );
        assert_ne!(
            bvh_overlay_color(&first, BvhOverlayColorMode::CellId),
            bvh_overlay_color(&different, BvhOverlayColorMode::CellId),
        );
    }

    #[test]
    fn bvh_leaf_aabb_converts_prl_arrays_to_renderer_vectors() {
        let leaf = postretro_render_data::geometry::BvhLeaf {
            aabb_min: [-1.0, 2.0, 3.5],
            material_bucket_id: 0,
            aabb_max: [4.0, 5.25, 6.0],
            index_offset: 0,
            index_count: 0,
            cell_id: 0,
            chunk_range_start: 0,
            chunk_range_count: 0,
        };

        let (min, max) = bvh_leaf_aabb(&leaf);

        assert_eq!(min, Vec3::new(-1.0, 2.0, 3.5));
        assert_eq!(max, Vec3::new(4.0, 5.25, 6.0));
    }

    #[test]
    fn cell_overlay_color_uses_drawable_visible_cells() {
        let visible = postretro_visibility::VisibleCells::Culled(vec![2]);
        let drawable = cell(false, 1);

        assert_eq!(
            cell_overlay_color(2, &drawable, &visible),
            Some(COLOR_CELL_VISIBLE),
        );
        assert_eq!(
            cell_overlay_color(1, &drawable, &visible),
            Some(COLOR_CELL_HIDDEN),
        );
    }

    #[test]
    fn cell_overlay_draw_all_uses_distinct_fallback_color() {
        let drawable = cell(false, 1);

        assert_eq!(
            cell_overlay_color(0, &drawable, &postretro_visibility::VisibleCells::DrawAll),
            Some(COLOR_CELL_DRAW_ALL_FALLBACK),
        );
        assert_ne!(COLOR_CELL_DRAW_ALL_FALLBACK, COLOR_CELL_VISIBLE);
    }

    #[test]
    fn cell_overlay_skips_solid_and_marks_empty_non_solid_cells_neutral() {
        let visible = postretro_visibility::VisibleCells::Culled(vec![0]);

        assert_eq!(cell_overlay_color(0, &cell(true, 1), &visible), None);
        assert_eq!(
            cell_overlay_color(0, &cell(false, 0), &visible),
            Some(COLOR_CELL_EMPTY),
        );
    }

    #[test]
    fn portal_edges_close_polygon_loop() {
        let portal = postretro_level_loader::PortalData {
            polygon: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            front_cell: 0,
            back_cell: 1,
        };

        assert_eq!(
            portal_edges(&portal),
            vec![
                (Vec3::ZERO, Vec3::X),
                (Vec3::X, Vec3::Y),
                (Vec3::Y, Vec3::ZERO)
            ],
        );
    }
}
