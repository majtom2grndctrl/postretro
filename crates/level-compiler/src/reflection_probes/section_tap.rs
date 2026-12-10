// Test tap on the probe stage's in-memory id 54, encoded before pack writes it: a scale run raises the cap past what `from_bytes` accepts, so the section is compared before any decode.
// See: context/lib/build_pipeline.md §Compiler pipeline step 14 · resource_management.md §5

use std::cell::RefCell;

use postretro_level_format::reflection_probes::ReflectionProbesSection;

/// The stage's section as the stage returned it, encoded, before any decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TappedSection {
    pub(crate) probes: usize,
    pub(crate) bytes: Vec<u8>,
}

enum Tap {
    Off,
    Armed,
    Filed(Option<TappedSection>),
}

thread_local! {
    static TAP: RefCell<Tap> = const { RefCell::new(Tap::Off) };
}

/// Arm the tap on this thread: the next pipeline run here files its id 54.
pub(crate) fn arm_section_tap() {
    TAP.with(|tap| *tap.borrow_mut() = Tap::Armed);
}

/// File the stage's section when the tap is armed. Unarmed, it encodes
/// nothing, so a run without a tap pays no copy.
pub(crate) fn tap_section(section: Option<&ReflectionProbesSection>) {
    TAP.with(|tap| {
        let mut tap = tap.borrow_mut();
        if matches!(*tap, Tap::Armed) {
            *tap = Tap::Filed(section.map(|section| TappedSection {
                probes: section.probes.len(),
                bytes: section.to_bytes(),
            }));
        }
    });
}

/// What the last armed run filed: `None` when no run reached the stage,
/// `Some(None)` when the stage kept no probe. Disarms the tap.
pub(crate) fn take_section_tap() -> Option<Option<TappedSection>> {
    TAP.with(
        |tap| match std::mem::replace(&mut *tap.borrow_mut(), Tap::Off) {
            Tap::Filed(section) => Some(section),
            Tap::Off | Tap::Armed => None,
        },
    )
}
