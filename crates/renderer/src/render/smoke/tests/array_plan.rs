// Decoded sprite-array planning and device-limit fallback tests.

use postretro_render_cpu::smoke::SpriteFrame;

use super::super::array_plan::{log_sprite_frame_count_past_device_limit, plan_sprite_array};

fn frame(width: u32, height: u32, bytes: usize, fill: u8) -> SpriteFrame {
    SpriteFrame {
        data: vec![fill; bytes],
        width,
        height,
    }
}

#[test]
fn sprite_array_plan_keeps_every_layer_up_to_the_device_limit() {
    let input = [frame(2, 3, 24, 10), frame(2, 3, 24, 20)];

    let plan = plan_sprite_array(&input, 2).expect("both layers fit");

    assert_eq!((plan.width, plan.height), (2, 3));
    assert_eq!(plan.frame_count(), 2);
    assert!(!plan.over_layer_limit());
    assert_eq!(plan.frames[0].data, vec![10; 24]);
    assert_eq!(plan.frames[1].data, vec![20; 24]);
}

#[test]
fn sprite_array_plan_past_the_layer_limit_keeps_the_first_frame_alone() {
    let frames = vec![frame(1, 1, 4, 255); 257];

    let plan = plan_sprite_array(&frames, 256).expect("frame zero is a safe fallback");

    assert!(plan.over_layer_limit());
    assert_eq!(plan.requested_frame_count, 257);
    assert_eq!(plan.frame_count(), 1);
    assert_eq!(plan.frames[0].data, vec![255; 4]);
}

#[test]
fn sprite_array_plan_draws_nothing_for_no_frames_or_malformed_ones() {
    for (what, input) in [
        ("no frames", vec![]),
        ("a short payload", vec![frame(2, 2, 15, 0)]),
        ("a long payload", vec![frame(2, 2, 17, 0)]),
        ("a zero extent", vec![frame(0, 1, 0, 0)]),
        (
            "an extent past 32 bits of bytes",
            vec![frame(u32::MAX, u32::MAX, 0, 0)],
        ),
        ("two extents", vec![frame(1, 1, 4, 0), frame(2, 1, 8, 0)]),
    ] {
        assert!(plan_sprite_array(&input, 256).is_none(), "{what}");
    }
}

#[test]
fn oversized_sprite_collection_logs_an_error_before_gpu_upload() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let capture = LogCapture::start();
    log_sprite_frame_count_past_device_limit("test", 257, 256);
    capture.assert_logged_once(
        Level::Error,
        "[Smoke] Collection 'test' requires 257 sprite frame array layers, exceeding device maxTextureArrayLayers 256; falling back to frame 0 as one array layer",
    );
}
