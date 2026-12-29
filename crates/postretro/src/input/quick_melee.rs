// Quick melee has no engine default inputs, so a mod that gives its player a
// weapon for it and binds nothing hears about it at load.
// See: context/lib/input.md §2

use postretro_scripting_core::runtime::ModInputBlock;

use super::commands::Command;
use super::input_names::DeviceClass;

/// The device classes the mod's `input` block says nothing of quick melee on.
/// An authored empty list is an answer: the mod leaves the class to its players.
fn unnamed_classes(block: Option<&ModInputBlock>) -> impl Iterator<Item = DeviceClass> {
    let entry = block.and_then(|block| {
        let mut entries = block.commands.iter().rev();
        entries.find(|entry| entry.id == Command::QuickMelee.id())
    });
    DeviceClass::ALL.into_iter().filter(move |class| {
        entry.is_none_or(|entry| match class {
            DeviceClass::KeyboardMouse => entry.keyboard_mouse.is_none(),
            DeviceClass::Gamepad => entry.gamepad.is_none(),
        })
    })
}

/// Warn once for each device class a mod's own quick-melee weapon has no input
/// on. Call at mod load, for a mod whose player or weapon names one by `quickMelee`.
pub fn warn_unbound_quick_melee(block: Option<&ModInputBlock>) {
    for class in unnamed_classes(block) {
        log::warn!(
            "[Input] input block: `{}` has no input on {class}: a `quickMelee` of the mod's \
             names a weapon and the engine binds nothing by default; name its inputs in \
             `input.commands`, or `{class}: []` to leave it to the player",
            Command::QuickMelee.id(),
            class = class.manifest_key(),
        );
    }
}
