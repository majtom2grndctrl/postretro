//! The probe residency modes end to end, from a PRL on disk through the
//! loader's residency rule to the session and the settle answer: unset and
//! `stream` stream; `all-resident` within the ceilings loads whole with no
//! session and no warning, even past the compiled bound; past a ceiling it
//! warns once naming the class's count and streams, settling as stream mode.
//! See: context/lib/rendering_pipeline.md §4 · context/lib/resource_management.md §5.3

use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;
use postretro_level_format::reflection_probes::WATER_PROBE_CEILING;
use postretro_level_loader::ReflectionProbeStreamingMode::{AllResident, Stream};
use postretro_test_log_capture::LogCapture;

use super::ProbeLevelView;
use super::test_fixture::{PROBES, StreamedProbePrl};
use super::tests::Harness;
use crate::session::level_streaming::settle::ResourceSettle;

// AC 33: a level within its ceilings whose five probes pass its bound of two
// (three slots) loads all-resident when asked, every tile in hand, with no
// probe session, so its probes answer the settle check as not streamed, and
// nothing warns; the same file streams under `stream`.
#[test]
fn all_resident_within_the_ceilings_loads_whole_without_a_session_or_a_warning() {
    let prl = StreamedProbePrl::write(2);
    let capture = LogCapture::start();
    let world = prl.load_in(AllResident);
    assert_eq!(world.reflection_probe_streaming, AllResident);
    assert!(world.reflection_probe_stream.is_none());
    let section = world.reflection_probes.as_ref().unwrap();
    assert_eq!(section.probes.len(), PROBES as usize);
    assert!(!section.water.colour.is_empty(), "every tile loaded");
    assert!(
        ProbeLevelView::of(&world).is_none(),
        "no streamed view, so no session: the settle check reads not streamed"
    );
    // The fixture's other sections warn for reasons of their own.
    let probe_warnings: Vec<_> = capture
        .records()
        .into_iter()
        .filter(|record| {
            record.level <= log::Level::Warn && record.message.to_lowercase().contains("probe")
        })
        .collect();
    assert!(probe_warnings.is_empty(), "{probe_warnings:?}");

    let streamed = prl.load_in(Stream);
    assert_eq!(streamed.reflection_probe_streaming, Stream);
    assert!(ProbeLevelView::of(&streamed).is_some());
}

// AC 33: `all-resident` on a level one probe past the water ceiling warns
// once, naming the class's count, streams both pools, and settles exactly as
// stream mode: the settle set holds the reveal until it is resident.
#[test]
fn all_resident_past_the_water_ceiling_warns_with_its_count_and_settles_as_stream_mode() {
    let count = WATER_PROBE_CEILING as u32 + 1;
    let prl = StreamedProbePrl::write_of(count, WATER_PROBE_CEILING as u32);
    let world = prl.load_in(AllResident);
    assert_eq!(world.reflection_probe_streaming, Stream);
    let capture = LogCapture::start();
    let mut harness = Harness::over(prl, world, 21);
    capture.assert_logged_once(
        log::Level::Warn,
        "[Probe streaming] all-resident was requested, but the level's 257 water probes pass \
         the 256 water ceiling; both pools stream",
    );
    assert_eq!(harness.slots, WATER_PROBE_CEILING);

    harness.frame(0, true);
    assert!(matches!(
        harness.level.probe_settle(),
        ResourceSettle::Unsettled(_)
    ));
    harness.run_until(0, true, "the settle set resident", |h| {
        h.level.probe_settle() == ResourceSettle::Settled
    });
    let controller = harness.probe().controller();
    let settle_set = controller.settle_set(Water);
    assert!(!settle_set.is_empty());
    assert!(
        settle_set
            .iter()
            .all(|&probe| controller.is_resident(Water, probe)
                || controller.refused(Water).contains(&probe))
    );
}
