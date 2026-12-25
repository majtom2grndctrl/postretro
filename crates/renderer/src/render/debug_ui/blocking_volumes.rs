// Diagnostics-panel blocking-volume overlay: its switch, and the colour that tells each kind apart.
// See: context/lib/rendering_pipeline.md §12

use super::Renderer;

/// Outline of a volume that stops players and NPCs.
pub const BLOCKS_EVERYONE_COLOR: [u8; 4] = [255, 60, 60, 255];
/// Outline of a volume that stops players alone.
pub const BLOCKS_PLAYERS_COLOR: [u8; 4] = [190, 90, 255, 255];
/// Outline of a volume that stops NPCs alone.
pub const BLOCKS_NPCS_COLOR: [u8; 4] = [60, 255, 90, 255];

/// The overlay's checkbox and its legend: each name in the colour it is drawn.
pub(super) fn draw(ui: &mut egui::Ui, renderer: &mut Renderer) {
    let mut shown = renderer.blocking_volume_overlay_enabled();
    if ui.checkbox(&mut shown, "Blocking volumes").changed() {
        renderer.toggle_blocking_volume_overlay();
    }
    ui.horizontal(|ui| {
        ui.label("stops:");
        for (stops, [r, g, b, _]) in [
            ("everyone", BLOCKS_EVERYONE_COLOR),
            ("players", BLOCKS_PLAYERS_COLOR),
            ("NPCs", BLOCKS_NPCS_COLOR),
        ] {
            ui.colored_label(egui::Color32::from_rgb(r, g, b), stops);
        }
    });
}
