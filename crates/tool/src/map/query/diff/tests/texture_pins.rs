//! `diff` pins on texture lock and the texture sizes TrenchBroom finds.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;

use super::super::tests::{diff, diff_sized};
use super::super::textures::TextureSizes;
use super::fixtures::*;

const TEXTURE: &str = "metal/plate";
const TOP: usize = 3;

fn write_png(path: &Path, size: u32) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    let file = std::fs::File::create(path).expect("a png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size, size);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("a header");
    writer
        .write_image_data(&vec![0; (size * size) as usize])
        .expect("pixels");
}

/// A mod folder whose `textures/` holds `metal/plate.png`, `size` square,
/// and the sizes a map in its `maps/` sees.
fn content_tree(root: &Path, size: u32) -> TextureSizes {
    write_png(&root.join("textures/metal/plate.png"), size);
    TextureSizes::for_map(&root.join("maps/x.map"))
}

/// One box, offsets as given, in Standard or Valve 220.
fn box_map(
    min: [f64; 3],
    max: [f64; 3],
    texture: &str,
    offsets: [[f64; 2]; 6],
    scale: f64,
    standard: bool,
) -> String {
    map(&[ws(&[textured_box(
        min, max, texture, offsets, scale, standard,
    )])])
}

fn moved_box(
    shift: f64,
    texture: &str,
    offsets: [[f64; 2]; 6],
    scale: f64,
    standard: bool,
) -> String {
    box_map(
        [shift, 0.0, 0.0],
        [shift + 64.0, 64.0, 64.0],
        texture,
        offsets,
        scale,
        standard,
    )
}

/// TrenchBroom's lock offsets for a +100 move, with the top face's u
/// offset then set to `top`.
fn with_top(size: f64, scale: f64, standard: bool, top: f64) -> [[f64; 2]; 6] {
    let mut offsets = locked_offsets([100.0, 0.0, 0.0], [size, size], scale, standard);
    offsets[TOP][0] = top;
    offsets
}

const MOVED: &str = "~ brush[0,0,0..64,64,64] -> brush[100,0,0..164,64,64]: moved";
const RETEXTURED: &str = "~ brush[0,0,0..64,64,64] -> brush[100,0,0..164,64,64]: moved, retextured";

/// Research pin R-98 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_treats_texture_lock_offset_shift_modulo_texture_width_as_moved_when_texture_found() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let sizes = content_tree(directory.path(), 64);
    for standard in [false, true] {
        let a = moved_box(0.0, TEXTURE, NO_OFFSETS, 1.0, standard);
        let b1 = moved_box(
            100.0,
            TEXTURE,
            with_top(64.0, 1.0, standard, 28.0),
            1.0,
            standard,
        );
        let b2 = moved_box(
            100.0,
            TEXTURE,
            with_top(64.0, 1.0, standard, 29.0),
            1.0,
            standard,
        );
        assert_eq!(
            diff_sized(&a, &b1, &sizes, &sizes),
            [MOVED],
            "standard: {standard}"
        );
        assert_eq!(
            diff_sized(&a, &b2, &sizes, &sizes),
            [RETEXTURED],
            "standard: {standard}"
        );
    }
}

/// Research pin R-81 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_an_unlocked_move_as_retextured_when_texture_found() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let sizes = content_tree(directory.path(), 64);
    for standard in [false, true] {
        let a = moved_box(0.0, TEXTURE, NO_OFFSETS, 1.0, standard);
        let b = moved_box(100.0, TEXTURE, NO_OFFSETS, 1.0, standard);
        assert_eq!(
            diff_sized(&a, &b, &sizes, &sizes),
            [RETEXTURED],
            "standard: {standard}"
        );
    }
    let trigger = |shift: f64| {
        map(&[
            ws(&[]),
            ent(
                &[("classname", "trigger_volume")],
                &[textured_box(
                    [shift, 0.0, 0.0],
                    [shift + 64.0, 64.0, 64.0],
                    TEXTURE,
                    NO_OFFSETS,
                    1.0,
                    false,
                )],
            ),
        ])
    };
    assert_eq!(
        diff_sized(&trigger(0.0), &trigger(100.0), &sizes, &sizes),
        [
            "~ trigger_volume[0,0,0..64,64,64] -> trigger_volume[100,0,0..164,64,64]: moved",
            "~ brush[0,0,0..64,64,64] -> brush[100,0,0..164,64,64]: moved, retextured",
        ]
    );
}

/// Research pin R-100 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_accepts_whole_texel_lock_shifts_as_moved_when_texture_not_found() {
    let a = moved_box(0.0, TEXTURE, NO_OFFSETS, 1.0, false);
    for (top, expected) in [(28.0, MOVED), (29.0, MOVED), (28.5, RETEXTURED)] {
        let b = moved_box(100.0, TEXTURE, with_top(64.0, 1.0, false, top), 1.0, false);
        assert_eq!(diff(&a, &b), [expected], "top offset {top}");
    }
}

/// Research pin R-101 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_trenchbroom_locked_moves_east_and_west_as_moved_both_ways() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let sizes = content_tree(directory.path(), 64);
    let a = moved_box(0.0, TEXTURE, NO_OFFSETS, 1.0, false);
    let east = moved_box(
        100.0,
        TEXTURE,
        locked_offsets([100.0, 0.0, 0.0], [64.0, 64.0], 1.0, false),
        1.0,
        false,
    );
    let west = moved_box(
        -100.0,
        TEXTURE,
        locked_offsets([-100.0, 0.0, 0.0], [64.0, 64.0], 1.0, false),
        1.0,
        false,
    );
    assert!(
        east.contains(" -36 ]"),
        "TrenchBroom writes -36 on the top face"
    );
    assert_eq!(diff_sized(&a, &east, &sizes, &sizes), [MOVED]);
    assert_eq!(
        diff_sized(&a, &west, &sizes, &sizes),
        ["~ brush[0,0,0..64,64,64] -> brush[-100,0,0..-36,64,64]: moved"]
    );
    assert_eq!(
        diff_sized(&east, &a, &sizes, &sizes),
        ["~ brush[100,0,0..164,64,64] -> brush[0,0,0..64,64,64]: moved"]
    );
}

/// Research pin R-103 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_accepts_a_fractional_texel_lock_shift_as_moved_at_scale_075() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let sizes = content_tree(directory.path(), 64);
    let a = moved_box(0.0, TEXTURE, NO_OFFSETS, 0.75, false);
    let b = moved_box(
        100.0,
        TEXTURE,
        with_top(64.0, 0.75, false, -5.333_333_5),
        0.75,
        false,
    );
    let b2 = moved_box(
        100.0,
        TEXTURE,
        with_top(64.0, 0.75, false, -5.833_3),
        0.75,
        false,
    );
    assert_eq!(diff_sized(&a, &b, &sizes, &sizes), [MOVED]);
    assert_eq!(diff_sized(&a, &b2, &sizes, &sizes), [RETEXTURED]);
}

/// Research pin R-104 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_reports_an_unlocked_move_as_moved_only_when_texture_not_found() {
    for standard in [false, true] {
        let a = moved_box(0.0, TEXTURE, NO_OFFSETS, 1.0, standard);
        let b = moved_box(100.0, TEXTURE, NO_OFFSETS, 1.0, standard);
        assert_eq!(diff(&a, &b), [MOVED], "standard: {standard}");
    }
}

/// Research pin R-105 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_resolves_texture_names_the_way_trenchbroom_finds_them() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let sizes = content_tree(directory.path(), 64);
    let names = ["plate", "textures/metal/plate", "METAL/PLATE"];
    let build = |shift: f64, offsets: [[[f64; 2]; 6]; 3]| {
        let brushes: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(slot, name)| {
                let low = slot as f64 * 1000.0 + shift;
                textured_box(
                    [low, 0.0, 0.0],
                    [low + 64.0, 64.0, 64.0],
                    name,
                    offsets[slot],
                    1.0,
                    false,
                )
            })
            .collect();
        map(&[ws(&brushes)])
    };
    let unfound = locked_offsets([100.0, 0.0, 0.0], [1.0, 1.0], 1.0, false);
    let a = build(0.0, [NO_OFFSETS; 3]);
    let b = build(100.0, [unfound, unfound, with_top(64.0, 1.0, false, 29.0)]);
    assert_eq!(
        diff_sized(&a, &b, &sizes, &sizes),
        [
            "~ brush[0,0,0..64,64,64] -> brush[100,0,0..164,64,64]: moved",
            "~ brush[1000,0,0..1064,64,64] -> brush[1100,0,0..1164,64,64]: moved",
            "~ brush[2000,0,0..2064,64,64] -> brush[2100,0,0..2164,64,64]: moved, retextured",
        ]
    );
}

/// Research pin R-106 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_uses_each_sides_content_tree_texture_size_for_lock_shifts() {
    let first = tempfile::tempdir().expect("a temp dir");
    let second = tempfile::tempdir().expect("a temp dir");
    let sixty_four = content_tree(first.path(), 64);
    let forty_eight = content_tree(second.path(), 48);
    let a = moved_box(0.0, TEXTURE, NO_OFFSETS, 1.0, false);
    // Unwrapped lock shifts elsewhere, so only the top face is in question.
    for (top, expected) in [
        (-36.0, MOVED),
        (44.0, MOVED),
        (-84.0, MOVED),
        (-92.0, RETEXTURED),
    ] {
        let b = moved_box(100.0, TEXTURE, with_top(1e9, 1.0, false, top), 1.0, false);
        assert_eq!(
            diff_sized(&a, &b, &sixty_four, &forty_eight),
            [expected],
            "top offset {top}"
        );
        let back = diff_sized(&b, &a, &forty_eight, &sixty_four);
        assert_eq!(back.len(), 1);
        assert_eq!(
            back[0].ends_with("retextured"),
            expected.ends_with("retextured"),
            "mirror of {top}"
        );
    }
}

/// Research pin R-107 (context/plans/done/E26--map-cli-read-surface/research.md).
#[test]
fn diff_accepts_a_locked_move_shift_as_moved_far_from_the_origin() {
    let directory = tempfile::tempdir().expect("a temp dir");
    let sizes = content_tree(directory.path(), 64);
    let far = |shift: f64, top: Option<f64>| {
        let mut offsets = if top.is_some() {
            locked_offsets([100.0, 0.0, 0.0], [64.0, 64.0], 0.75, false)
        } else {
            NO_OFFSETS
        };
        if let Some(top) = top {
            offsets[TOP][0] = top;
        }
        box_map(
            [30000.0 + shift, 0.0, 0.0],
            [30064.0 + shift, 64.0, 64.0],
            TEXTURE,
            offsets,
            0.75,
            false,
        )
    };
    let a = far(0.0, None);
    let b = far(100.0, Some(-5.332_031_2));
    let b2 = far(100.0, Some(-5.4));
    let moved = "~ brush[30000,0,0..30064,64,64] -> brush[30100,0,0..30164,64,64]: moved";
    assert_eq!(diff_sized(&a, &b, &sizes, &sizes), [moved]);
    assert_eq!(
        diff_sized(&a, &b2, &sizes, &sizes),
        [format!("{moved}, retextured")]
    );
}

// Regression: a scale written 0 then 1 on a brush that did not move read as
// retextured, though TrenchBroom and the compilers draw both alike.
#[test]
fn diff_reads_a_zero_scale_as_one_on_a_brush_that_did_not_move() {
    for standard in [false, true] {
        let zero = moved_box(0.0, TEXTURE, NO_OFFSETS, 0.0, standard);
        let one = moved_box(0.0, TEXTURE, NO_OFFSETS, 1.0, standard);
        let two = moved_box(0.0, TEXTURE, NO_OFFSETS, 2.0, standard);
        assert!(diff(&zero, &one).is_empty(), "standard: {standard}");
        assert_eq!(
            diff(&zero, &two),
            ["~ brush[0,0,0..64,64,64] -> brush[0,0,0..64,64,64]: retextured"],
            "standard: {standard}"
        );
    }
}
