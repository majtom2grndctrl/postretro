// A wgpu error raised while a capture run draws ends as that capture's error.
// See: context/lib/testing_guide.md

use anyhow::Context;

use super::super::list::{CaptureList, DueCapture};
use super::super::section::{CaptureFrame, CapturePose};
use super::*;

fn due() -> DueCapture {
    let frame = CaptureFrame {
        tick: 7,
        output: "p.png".into(),
        resolution: [64, 48],
        pose: CapturePose::PlayerView { viewmodel: false },
    };
    CaptureList::new(vec![frame]).take_due(7).remove(0)
}

const NAMED: &str = "capture.frames[0] at tick 7 to `p.png` failed";

#[test]
fn a_raised_error_fails_the_draw_that_returned_well() {
    assert_eq!(or_gpu_error(Ok(3), None).unwrap(), 3);
    let error = or_gpu_error(Ok(3), Some("out of memory".into()))
        .with_context(|| due().failure())
        .unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        format!("{NAMED}: wgpu error: out of memory")
    );
}

#[test]
fn a_raised_error_explains_the_draw_that_failed_and_keeps_its_own_reason() {
    let error = or_gpu_error::<()>(Err(anyhow!("no pixels")), Some("bad buffer".into()))
        .with_context(|| due().failure())
        .unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        format!("{NAMED}: wgpu error: bad buffer: no pixels")
    );
}

// Through a real device: without the hold this panics.
#[test]
fn a_held_renderer_returns_its_validation_error_to_the_step_that_raised_it() {
    let Some(renderer) = crate::level_load::test_support::offscreen_renderer_or_skip(
        "a_held_renderer_returns_its_validation_error_to_the_step_that_raised_it",
    ) else {
        return;
    };
    hold_gpu_errors(&renderer);
    or_raised(Ok(()), &renderer).expect("nothing raised yet");
    renderer.provoke_uncaptured_validation_error();
    let error = or_raised(Ok(()), &renderer)
        .with_context(|| due().failure())
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.starts_with(&format!("{NAMED}: wgpu error: ")),
        "{message}"
    );
    or_raised(Ok(()), &renderer).expect("the next step owes nothing for it");
}

// Every step that can raise one takes it before the next step runs.
#[test]
fn every_step_of_a_run_takes_the_errors_it_raised() {
    let install = include_str!("install.rs");
    let at = |source: &str, call: &str| {
        source
            .find(call)
            .unwrap_or_else(|| panic!("`{call}` is called"))
    };
    let built = at(install, "Renderer::new_offscreen(");
    let held = at(install, "hold_gpu_errors(&renderer);");
    assert!(built < held && held < at(install, "render_options::apply("));
    assert!(at(install, "install_level_into_renderer(&mut") < at(install, "or_raised(residency"));

    let session = include_str!("session.rs");
    let body = |name: &str| {
        let from = &session[at(session, name)..];
        &from[..at(from, "\n    }\n")]
    };
    let first = body("fn present_installed_level(");
    assert!(at(first, "self.or_raised(Ok(()))") < at(first, "self.present("));
    let present = body("fn present(");
    let raised = at(present, "self.or_raised(Ok(()))");
    assert!(at(present, "self.advance_presentation(") < raised);
    assert!(raised < at(present, "match self.mode"));

    let draw = include_str!("draw.rs");
    let whole = at(draw, "let drawn = self.draw_frame(");
    assert!(whole < at(draw, "self.or_raised(drawn)"));
}
