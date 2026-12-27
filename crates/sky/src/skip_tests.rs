use super::*;
use postretro_level_format::sky::SkyImageFormat;

const WIDTH: u32 = 32;
const HEIGHT: u32 = 12;

fn paint(format: SkyImageFormat, texel: impl Fn(u32, u32) -> Vec<u8>) -> SkyImage {
    let bytes = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .flat_map(|(x, y)| texel(x, y))
        .collect();
    SkyImage {
        format,
        width: WIDTH,
        height: HEIGHT,
        bytes,
    }
}

/// Clear above row 8, solid below, but for one soft texel in the third column.
fn skyline() -> SkyImage {
    paint(SkyImageFormat::Colour, |x, y| {
        let alpha = match (x, y) {
            (_, y) if y < 8 => 0,
            (20, 9) => 200,
            _ => 255,
        };
        vec![9, 9, 9, alpha]
    })
}

fn order(painted: impl Fn(u32, u32) -> bool) -> SkyImage {
    paint(SkyImageFormat::Order, |x, y| {
        vec![if painted(x, y) { 254 } else { ORDER_OUTSIDE }]
    })
}

#[test]
fn a_tile_is_empty_mixed_or_solid_by_its_paint_and_rows_round_up() {
    let map = SkipMap::new(&skyline());
    let (none, mixed, solid) = (SKIP_EMPTY, SKIP_MIXED, SKIP_SOLID);
    assert_eq!(
        map.classes(),
        [none, none, none, none, solid, solid, mixed, solid]
    );
}

#[test]
fn what_glows_shows_and_what_can_go_is_not_solid() {
    let mut map = SkipMap::new(&skyline());
    map.glow(&paint(SkyImageFormat::Colour, |x, y| {
        // Alpha says nothing of glow; only a channel that is not black does.
        vec![0, u8::from((x, y) == (10, 3)), 0, 255]
    }));
    map.streak(&order(|x, y| (x, y) == (31, 0)));
    map.hides(&order(|x, y| (x, y) == (0, 11)));
    let classes = map.classes();
    assert_eq!(
        classes[..4],
        [SKIP_EMPTY, SKIP_MIXED, SKIP_EMPTY, SKIP_MIXED]
    );
    assert_eq!(
        classes[4..],
        [SKIP_MIXED, SKIP_SOLID, SKIP_MIXED, SKIP_SOLID]
    );
    map.hides_all();
    assert!(!map.classes().contains(&SKIP_SOLID));
}

#[test]
fn a_map_of_another_size_is_read_under_each_texels_middle() {
    let mut map = SkipMap::new(&skyline());
    let half = SkyImage {
        format: SkyImageFormat::Order,
        width: 2,
        height: 1,
        bytes: vec![ORDER_OUTSIDE, 0],
    };
    map.hides(&half);
    assert_eq!(
        map.classes()[4..],
        [SKIP_SOLID, SKIP_SOLID, SKIP_MIXED, SKIP_MIXED]
    );
}
