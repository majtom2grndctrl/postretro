// The sky stage's cache: what misses, what is repeated, and what one bake holds in memory.
// See: context/lib/testing_guide.md §Resource bounds

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io;

use log::Level;
use postretro_level_format::sky::{SkyImage, SkyImageFormat, StoredSkyImage};
use postretro_level_loader::decode_skies;
use postretro_sim::alloc_probe::{PeakWindow, run_alone_in_process};
use postretro_sky::SkyDocument;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::*;

const SIDE: [u32; 2] = [2048, 1024];
const ONE_IMAGE: usize = 8 << 20;

/// PNGs by name; `locked` ones exist and cannot be read.
#[derive(Default)]
struct Files {
    pngs: BTreeMap<String, Vec<u8>>,
    locked: Cell<bool>,
}

impl SkyImageFiles for Files {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        if self.locked.get() {
            return Err(io::Error::other("locked"));
        }
        Ok(self.pngs.get(name).cloned())
    }
}

/// A `width` by `height` PNG whose texels vary by `shade`.
fn png([width, height]: [u32; 2], shade: u8) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| {
        image::Rgba([shade, x as u8, y as u8, 255])
    });
    let mut file = io::Cursor::new(Vec::new());
    image.write_to(&mut file, image::ImageFormat::Png).unwrap();
    file.into_inner()
}

fn layer(image: &str) -> Value {
    json!({ "kind": "horizon", "image": image })
}

fn sky(name: &str, wind: f64, layers: Value) -> Value {
    json!({
        "name": name,
        "zenith": [0.1, 0.1, 0.1],
        "horizon": [0.2, 0.2, 0.2],
        "wind": wind,
        "moon": { "angles": [0, 0, 0], "color": [0, 0, 0] },
        "cityGlow": { "color": [0, 0, 0], "strength": 1 },
        "layers": layers,
    })
}

/// The skies of a level that wears `roof` alone.
fn checked(document: &str) -> Vec<CheckedSky> {
    let document = SkyDocument::from_json(document).expect("a sound document");
    let (skies, warnings) = document.check(|name| name == "roof");
    assert!(warnings.is_empty(), "{warnings:?}");
    skies
}

fn document(skies: Value) -> String {
    json!({ "version": 1, "skies": skies }).to_string()
}

/// `roof`, whose second layer names an image that is not there.
fn roof(wind: f64) -> Vec<CheckedSky> {
    let layers = json!([layer("skies/city"), layer("skies/absent")]);
    checked(&document(json!([sky("roof", wind, layers)])))
}

fn files() -> Files {
    let mut files = Files::default();
    files.pngs.insert("skies/city".into(), png([32, 16], 1));
    files
}

/// Bakes through `cache`; what came back, and whether it was served.
fn through(cache: &StageCache, skies: &[CheckedSky], files: &Files) -> (Assembled, Option<bool>) {
    let logs = LogCapture::start();
    let baked = bake_skies(skies, files, BlockCodec::Zstd, Some(cache));
    let served = logs
        .records()
        .iter()
        .find_map(|record| match &*record.message {
            "[cache] sky hit" => Some(true),
            "[cache] sky miss" => Some(false),
            _ => None,
        });
    (baked, served)
}

#[test]
fn a_warm_bake_equals_a_cold_one_and_repeats_its_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let files = files();
    let (cold, served) = through(&cache, &roof(0.0), &files);
    assert_eq!(served, Some(false));
    assert_eq!(cold.warnings.len(), 1, "{:?}", cold.warnings);
    assert_eq!(cold.section.skies[0].layers.len(), 1);

    let (warm, served) = through(&cache, &roof(0.0), &files);
    assert_eq!(served, Some(true));
    assert_eq!(warm, cold);
    assert_eq!(warm, bake_skies(&roof(0.0), &files, BlockCodec::Zstd, None));
}

#[test]
fn a_changed_value_or_image_misses_and_an_unworn_sky_or_a_comment_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let mut files = files();
    through(&cache, &roof(0.0), &files);

    // What a script's comment or another sky changes never reaches a worn one.
    let layers = json!([layer("skies/city"), layer("skies/absent")]);
    let worn = sky("roof", 0.0, layers);
    let other = sky("cellar", 5.0, json!([layer("skies/city")]));
    let spaced = serde_json::to_string_pretty(&json!({
        "skies": [other, worn], "version": 1
    }));
    let (_, served) = through(&cache, &checked(&spaced.unwrap()), &files);
    assert_eq!(served, Some(true));

    let (turned, served) = through(&cache, &roof(90.0), &files);
    assert_eq!(served, Some(false), "a value");
    assert_eq!(turned.section.skies[0].wind, 90.0);

    files.pngs.insert("skies/city".into(), png([32, 16], 2));
    let (repainted, served) = through(&cache, &roof(0.0), &files);
    assert_eq!(served, Some(false), "an image's bytes");
    let paint = repainted.section.images[0].decode().unwrap();
    assert_eq!(paint.texel(0, 0)[0], 2);

    files.pngs.insert("skies/absent".into(), png([32, 16], 3));
    let (whole, served) = through(&cache, &roof(0.0), &files);
    assert_eq!(served, Some(false), "an image that was missing");
    assert_eq!((whole.warnings.len(), whole.section.images.len()), (0, 2));

    files.pngs.insert("skies/city_e".into(), png([32, 16], 4));
    let (_, served) = through(&cache, &roof(0.0), &files);
    assert_eq!(served, Some(false), "a glow image laid beside one");
}

#[test]
fn a_bake_that_could_not_read_an_image_is_not_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    let files = files();
    files.locked.set(true);
    let (without, served) = through(&cache, &roof(0.0), &files);
    assert_eq!(served, None);
    assert!(without.section.skies[0].layers.is_empty());

    files.locked.set(false);
    let (with, served) = through(&cache, &roof(0.0), &files);
    assert_eq!(served, Some(false));
    assert_eq!(with.section.skies[0].layers.len(), 1);
}

#[test]
fn a_damaged_entry_is_baked_again() {
    assert!(unpack(Vec::new()).is_none());
    assert!(unpack(vec![0xff; 3]).is_none());
    assert!(
        unpack(vec![0xff; 64]).is_none(),
        "a tail longer than itself"
    );
}

/// Four images of [`ONE_IMAGE`] each: the whole bound.
fn full_level() -> (Vec<CheckedSky>, Files) {
    let names = ["a", "b", "c", "d"];
    let layers: Vec<Value> = names.iter().map(|name| layer(name)).collect();
    let skies = checked(&document(json!([sky("roof", 0.0, json!(layers))])));
    let mut files = Files::default();
    for (shade, name) in (0..).zip(names) {
        files.pngs.insert(name.into(), png(SIDE, shade));
    }
    (skies, files)
}

/// The compiler holds the stored section and one image being read, never the
/// thirty-two decoded megabytes a level may name.
#[test]
fn assembling_a_full_level_holds_one_decoded_image() {
    run_alone_in_process(
        module_path!(),
        "assembling_a_full_level_holds_one_decoded_image",
        || {
            let (skies, files) = full_level();
            for codec in [BlockCodec::Zstd, BlockCodec::Raw] {
                let window = PeakWindow::open();
                let baked = postretro_sky::assemble(&skies, &files, codec);
                let peak = window.peak_above_open();
                let largest = window.largest_since_open();
                let stored = baked.section.byte_len();
                assert_eq!(baked.section.images.len(), 4);
                // Its PNG, its texels, and the buffer it is encoded into.
                let one = files.pngs["a"].len() + 2 * ONE_IMAGE + (2 << 20);
                println!("{codec:?}: peak {peak}, stored {stored}, largest {largest}");
                assert!(peak <= stored + one, "{codec:?}: {peak} > {stored} + {one}");
            }
        },
    );
}

/// The loader holds the stored section, which was there already, and one
/// decoded image; nothing of either is left when both are dropped.
#[test]
fn decoding_a_full_level_holds_one_image_and_leaves_nothing() {
    run_alone_in_process(
        module_path!(),
        "decoding_a_full_level_holds_one_image_and_leaves_nothing",
        || {
            let (skies, files) = full_level();
            let bytes = postretro_sky::assemble(&skies, &files, BlockCodec::Zstd)
                .section
                .to_bytes();
            let stored = bytes.len();
            let whole = PeakWindow::open();
            let section = SkySection::from_bytes(bytes).unwrap();
            let (before, reading) = (whole.live_at_open(), whole.peak_above_open());
            drop(whole);
            assert!(reading < 1 << 20, "reading copies no image: {reading}");

            let window = PeakWindow::open();
            let mut taken = 0;
            let skies = decode_skies(&section, |_, image| taken += image.bytes.len());
            let peak = window.peak_above_open();
            println!("peak {peak}, stored {stored}, taken {taken}");
            assert_eq!(taken, 4 * ONE_IMAGE);
            assert!(peak <= ONE_IMAGE + (2 << 20), "{peak}");

            drop((window, skies, section));
            let left = postretro_sim::alloc_probe::ProcessCounters::read().live_bytes;
            let expected = before - stored;
            assert!(left <= expected + 4096, "{left} left of {expected}");
        },
    );
}

/// A size its bytes cannot reach is refused before anything that size is
/// allocated.
#[test]
fn a_false_image_size_allocates_nothing_large() {
    run_alone_in_process(
        module_path!(),
        "a_false_image_size_allocates_nothing_large",
        || {
            for codec in [BlockCodec::Zstd, BlockCodec::Raw] {
                let small = SkyImage {
                    format: SkyImageFormat::Colour,
                    width: 8,
                    height: 8,
                    bytes: vec![7; 256],
                };
                let mut image = StoredSkyImage::encode(&small, codec);
                (image.width, image.height) = (8192, 1024);
                let window = PeakWindow::open();
                assert!(image.decode().is_err(), "{codec:?}");
                let largest = window.largest_since_open();
                assert!(largest < 1 << 20, "{codec:?}: {largest}");
            }
        },
    );
}

#[test]
fn a_level_with_no_cache_says_nothing_of_one() {
    let logs = LogCapture::start();
    bake_skies(&roof(0.0), &files(), BlockCodec::Raw, None);
    logs.assert_nothing_above(Level::Debug);
}
