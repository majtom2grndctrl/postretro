// Which frames a contact sheet shows, and where each tile stands.
// See: context/lib/rendering_pipeline.md §7.8

use super::label::LABEL_HEIGHT;

/// The width of every tile's picture.
pub(super) const TILE_WIDTH: u32 = 320;
/// Between two tiles, and round the sheet.
const GAP: u32 = 4;

/// The video's frame that tile `tile` of `tiles` shows, both counted from 0. The
/// tiles are evenly spaced over `frames`, the first and the last included.
pub(super) fn frame_of(tile: u32, tiles: u32, frames: u32) -> u32 {
    let [tile, steps, last] = [tile, tiles - 1, frames - 1].map(u64::from);
    (tile * last / steps.max(1)) as u32
}

/// Tiles in rows, each a picture with its label below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SheetLayout {
    columns: u32,
    rows: u32,
    picture_height: u32,
}

impl SheetLayout {
    /// The rows and columns that bring a sheet of `tiles` nearest to square,
    /// for pictures of the shape of `resolution`.
    pub(super) fn new(tiles: u32, [width, height]: [u32; 2]) -> Self {
        let picture_height = (f64::from(TILE_WIDTH) * f64::from(height) / f64::from(width))
            .round()
            .max(1.0) as u32;
        (1..=tiles)
            .map(|columns| Self {
                columns,
                rows: tiles.div_ceil(columns),
                picture_height,
            })
            .min_by(|a, b| a.elongation().total_cmp(&b.elongation()))
            .expect("a sheet has a tile")
    }

    /// The longer side over the shorter.
    fn elongation(self) -> f64 {
        let [width, height] = self.size().map(f64::from);
        (width / height).max(height / width)
    }

    /// The sheet's, in pixels.
    pub(super) fn size(self) -> [u32; 2] {
        [
            GAP + self.columns * (TILE_WIDTH + GAP),
            GAP + self.rows * self.row_pitch(),
        ]
    }

    /// A tile's picture, in pixels.
    pub(super) fn picture(self) -> [u32; 2] {
        [TILE_WIDTH, self.picture_height]
    }

    /// The top left of tile `tile`'s picture.
    pub(super) fn picture_corner(self, tile: u32) -> [u32; 2] {
        [
            GAP + tile % self.columns * (TILE_WIDTH + GAP),
            GAP + tile / self.columns * self.row_pitch(),
        ]
    }

    /// The top left of the strip that holds tile `tile`'s label.
    pub(super) fn label_corner(self, tile: u32) -> [u32; 2] {
        let [x, y] = self.picture_corner(tile);
        [x, y + self.picture_height]
    }

    fn row_pitch(self) -> u32 {
        self.picture_height + LABEL_HEIGHT + GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_are_evenly_spaced_with_both_ends_included() {
        let spacing = |tiles, frames| {
            let shown: Vec<u32> = (0..tiles)
                .map(|tile| frame_of(tile, tiles, frames))
                .collect();
            assert_eq!((shown[0], shown[shown.len() - 1]), (0, frames - 1));
            let mut steps: Vec<u32> = shown.windows(2).map(|pair| pair[1] - pair[0]).collect();
            steps.sort_unstable();
            steps.dedup();
            steps
        };
        assert_eq!(spacing(24, 141), [6, 7]);
        assert_eq!(spacing(24, 237), [10, 11]);
        assert_eq!(spacing(24, 24), [1]);
        assert_eq!(spacing(2, 141), [140]);
        assert_eq!(spacing(2, u32::MAX), [u32::MAX - 1]);
        assert_eq!(frame_of(255, 256, u32::MAX), u32::MAX - 1);
    }

    #[test]
    fn sheet_is_the_nearest_to_square_its_tiles_allow() {
        let grid = |tiles, resolution| {
            let layout = SheetLayout::new(tiles, resolution);
            (layout.columns, layout.rows)
        };
        assert_eq!(grid(24, [1280, 720]), (4, 6));
        assert_eq!(grid(24, [720, 1280]), (7, 4));
        assert_eq!(grid(2, [1280, 720]), (1, 2));
        assert_eq!(grid(5, [64, 48]), (2, 3));
    }

    #[test]
    fn every_picture_is_320_wide_in_the_shape_of_its_frame() {
        for (resolution, picture) in [
            ([1280, 720], [320, 180]),
            ([160, 120], [320, 240]),
            ([64, 48], [320, 240]),
            ([1366, 768], [320, 180]),
            ([720, 1280], [320, 569]),
            ([8192, 2], [320, 1]),
        ] {
            assert_eq!(SheetLayout::new(24, resolution).picture(), picture);
        }
    }

    #[test]
    fn no_label_or_picture_covers_another() {
        let layout = SheetLayout::new(23, [160, 120]);
        let [width, height] = layout.size();
        let mut covered = vec![false; (width * height) as usize];
        for tile in 0..23 {
            let label = (layout.label_corner(tile), [TILE_WIDTH, LABEL_HEIGHT]);
            for ([left, top], [w, h]) in [(layout.picture_corner(tile), layout.picture()), label] {
                for (x, y) in (top..top + h).flat_map(|y| (left..left + w).map(move |x| (x, y))) {
                    let at = &mut covered[(y * width + x) as usize];
                    assert!(x < width && !*at, "tile {tile} at {x}, {y}");
                    *at = true;
                }
            }
        }
    }
}
