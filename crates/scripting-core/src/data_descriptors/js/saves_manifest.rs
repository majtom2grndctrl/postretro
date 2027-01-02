// QuickJS drain for the manifest's `saves` block. Classifies the raw JS value;
// the shared resolver owns every rule and warning.
// See: context/lib/scripting.md §5 (Durable State Store)

use super::super::saves_manifest::resolve_saves;
use super::super::*;
use super::loading_manifest::authored_field_js;

/// Drain the optional `saves` block; the default when the manifest has none.
/// Malformed counts warn and are clamped or defaulted; an unknown `onQuit` is
/// an error, as a VM access failure is.
pub fn drain_saves_js<'js>(
    obj: &Object<'js>,
    scope: &str,
) -> Result<SavesManifest, DescriptorError> {
    resolve_saves(scope, authored_field_js(obj, scope, "saves", "saves")?)
}
