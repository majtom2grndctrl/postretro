use super::*;
use crate::png_fixtures::{order as order_png, png, rgba};

#[test]
fn a_png_in_any_colour_type_gives_the_texels_painted() {
    let colour = |file: Vec<u8>| decode_png(&file, SkyImageFormat::Colour).unwrap().bytes;
    let painted = |x: u32, y: u32| [x as u8, y as u8 * 9, 255 - x as u8, (x * y) as u8];
    let expected: Vec<u8> = (0..5)
        .flat_map(|y| (0..7).flat_map(move |x| painted(x, y)))
        .collect();
    assert_eq!(colour(rgba(7, 5, painted)), expected);
    let rgb = png(ColorType::Rgb, 2, 1, &[1, 2, 3, 4, 5, 6]);
    assert_eq!(colour(rgb.clone()), [1, 2, 3, 255, 4, 5, 6, 255]);
    let normals = decode_png(&rgb, SkyImageFormat::Normal).unwrap();
    assert_eq!(normals.bytes, [1, 2, 4, 5]);
    assert_eq!(
        colour(png(ColorType::Grayscale, 1, 1, &[7])),
        [7, 7, 7, 255]
    );
    assert_eq!(png_size(&rgb).unwrap(), [2, 1]);
}

#[test]
fn an_order_map_keeps_every_shade_but_white_and_clear_apart() {
    let ramp = order_png(256, 2, |x, y| [x as u8, if y == 0 { 255 } else { 0 }]);
    let read = decode_png(&ramp, SkyImageFormat::Order).unwrap();
    let shades: Vec<u8> = (0..=254).chain([254]).collect();
    assert_eq!(read.bytes[..256], shades, "white shares the last shade");
    assert_eq!(read.bytes[256..], [ORDER_OUTSIDE; 256], "clear is no shade");
    let grey: Vec<u8> = (0..=255).flat_map(|shade| [shade; 3]).collect();
    let grey = png(ColorType::Rgb, 256, 1, &grey);
    let read = decode_png(&grey, SkyImageFormat::Order).unwrap();
    assert_eq!(read.bytes, shades, "a grey painted in colour is its shade");
}

#[test]
fn a_cut_or_flipped_png_is_refused() {
    let whole = rgba(16, 16, |x, y| [x as u8, y as u8, 3, 255]);
    for cut in [0, 10, whole.len() / 2, whole.len() - 13] {
        assert!(
            decode_png(&whole[..cut], SkyImageFormat::Colour).is_err(),
            "{cut}"
        );
    }
    let mut flipped = whole;
    let middle = flipped.len() / 2;
    flipped[middle] ^= 1;
    assert!(decode_png(&flipped, SkyImageFormat::Colour).is_err());
}
