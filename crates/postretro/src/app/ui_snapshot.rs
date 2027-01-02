// The last app-side step on a frame's UI snapshot: what its trees compute and
// draw is settled here, so the UI crate only looks values up.
// See: context/lib/ui.md §3

use crate::session::Session;

/// Evaluate the widget expressions of the snapshot's trees beside its slot
/// values, then put each glyph's art in place.
pub(crate) fn complete_ui_snapshot(
    snapshot: &mut postretro_ui::UiReadSnapshot,
    session: &mut Session,
) {
    session.ui_expressions.evaluate(
        snapshot.trees.iter().map(|entry| &entry.descriptor),
        &mut snapshot.slot_values,
    );
    super::glyph_art::resolve_snapshot_glyphs(snapshot, session);
}
