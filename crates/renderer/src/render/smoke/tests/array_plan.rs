// Decoded sprite-array planning and device-limit fallback tests.

use postretro_render_cpu::smoke::SpriteFrame;

use super::super::array_plan::{
    SpriteArrayFallback, log_sprite_frame_count_past_device_limit, plan_sprite_array,
    sprite_frame_count_fits_device, warn_sprite_array_invalid_input,
};

#[test]
fn sprite_array_plan_uses_one_layer_fallback_for_empty_input() {
    let plan = plan_sprite_array(&[], 256, 4096).expect("1x1 fallback fits");
    assert_eq!(plan.width, 1);
    assert_eq!(plan.height, 1);
    assert_eq!(plan.frame_count(), 1);
    assert_eq!(plan.fallback, Some(SpriteArrayFallback::InvalidInput));
}

#[test]
fn sprite_array_plan_keeps_single_frame_payload() {
    let frame = SpriteFrame {
        data: vec![0xFFu8; 4 * 2 * 2], // 2x2 white RGBA
        width: 2,
        height: 2,
    };
    let input = [frame];
    let plan = plan_sprite_array(&input, 256, 2).unwrap();
    assert_eq!(plan.width, 2);
    assert_eq!(plan.height, 2);
    assert_eq!(plan.frames.len(), 1);
    assert_eq!(plan.frames[0].data, vec![0xFFu8; 4 * 2 * 2]);
}

#[test]
fn sprite_array_plan_keeps_each_normalized_layer_payload() {
    let red = SpriteFrame {
        data: vec![
            255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ],
        width: 2,
        height: 2,
    };
    let blue = SpriteFrame {
        data: vec![
            0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255,
        ],
        width: 2,
        height: 2,
    };
    let input = [red.clone(), blue.clone()];
    let plan = plan_sprite_array(&input, 256, 2).unwrap();
    assert_eq!(plan.width, 2);
    assert_eq!(plan.height, 2);
    assert_eq!(plan.frames.len(), 2);
    assert_eq!(plan.frames[0].data, red.data);
    assert_eq!(plan.frames[1].data, blue.data);
}

#[test]
fn sprite_frame_count_at_device_limit_fits() {
    assert!(sprite_frame_count_fits_device(256, 256));
}

#[test]
fn sprite_frame_count_below_device_limit_fits() {
    assert!(sprite_frame_count_fits_device(255, 256));
}

#[test]
fn sprite_frame_count_above_device_limit_is_rejected() {
    assert!(!sprite_frame_count_fits_device(257, 256));
}

#[test]
fn oversized_sprite_array_plan_falls_back_to_one_layer() {
    let frames = vec![
        SpriteFrame {
            data: vec![255; 4],
            width: 1,
            height: 1,
        };
        257
    ];

    let plan = plan_sprite_array(&frames, 256, 1).expect("frame zero is a safe fallback");

    assert_eq!(plan.requested_frame_count, 257);
    assert_eq!(plan.fallback, Some(SpriteArrayFallback::FrameLayerLimit));
    assert_eq!(plan.frames.len(), 1);
    assert_eq!(plan.frames[0].data, vec![255; 4]);
}

#[test]
fn sprite_array_plan_accepts_extents_at_the_device_limit() {
    let input = [SpriteFrame {
        data: vec![0; 4 * 3 * 3],
        width: 3,
        height: 3,
    }];

    let plan = plan_sprite_array(&input, 1, 3).expect("extent at limit fits");

    assert_eq!(plan.width, 3);
    assert_eq!(plan.height, 3);
    assert_eq!(plan.fallback, None);
}

#[test]
fn sprite_array_plan_uses_fallback_for_an_extent_over_the_device_limit() {
    let input = [SpriteFrame {
        data: vec![0; 4 * 2 * 3],
        width: 2,
        height: 3,
    }];

    let plan = plan_sprite_array(&input, 1, 2).expect("1x1 fallback fits");

    assert_eq!(plan.width, 1);
    assert_eq!(plan.height, 1);
    assert_eq!(plan.frame_count(), 1);
    assert_eq!(plan.fallback, Some(SpriteArrayFallback::InvalidInput));
}

#[test]
fn sprite_array_plan_uses_fallback_for_short_or_long_rgba_payloads() {
    for data_len in [15, 17] {
        let input = [SpriteFrame {
            data: vec![0; data_len],
            width: 2,
            height: 2,
        }];

        let plan = plan_sprite_array(&input, 1, 2).expect("1x1 fallback fits");

        assert_eq!(plan.width, 1, "data length {data_len}");
        assert_eq!(plan.height, 1, "data length {data_len}");
        assert_eq!(plan.frame_count(), 1, "data length {data_len}");
        assert_eq!(plan.fallback, Some(SpriteArrayFallback::InvalidInput));
    }
}

#[test]
fn sprite_array_plan_uses_fallback_when_rgba_byte_count_overflows() {
    let input = [SpriteFrame {
        data: Vec::new(),
        width: u32::MAX,
        height: u32::MAX,
    }];

    let plan = plan_sprite_array(&input, 1, u32::MAX).expect("1x1 fallback fits");

    assert_eq!(plan.width, 1);
    assert_eq!(plan.height, 1);
    assert_eq!(plan.frame_count(), 1);
    assert_eq!(plan.fallback, Some(SpriteArrayFallback::InvalidInput));
}

#[test]
fn sprite_array_plan_uses_fallback_for_a_zero_extent() {
    let input = [SpriteFrame {
        data: Vec::new(),
        width: 0,
        height: 1,
    }];

    let plan = plan_sprite_array(&input, 1, 1).expect("1x1 fallback fits");

    assert_eq!(plan.width, 1);
    assert_eq!(plan.height, 1);
    assert_eq!(plan.fallback, Some(SpriteArrayFallback::InvalidInput));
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

#[test]
fn invalid_sprite_collection_warns_before_gpu_upload() {
    use log::Level;
    use postretro_test_log_capture::LogCapture;

    let capture = LogCapture::start();
    warn_sprite_array_invalid_input("test");
    capture.assert_logged_once(
        Level::Warn,
        "[Smoke][invalid-sprite-array] Collection 'test' has invalid sprite frame data or an extent unsupported by this device; falling back to a 1x1 white array layer",
    );
}
