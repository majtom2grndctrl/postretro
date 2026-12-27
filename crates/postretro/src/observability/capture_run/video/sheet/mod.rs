// The contact sheet: small pictures of some of a video's frames on one page, each
// over the tick it shows, for a reader that cannot play the video.
// See: context/lib/rendering_pipeline.md §7.8

mod digits;
mod label;
mod layout;
mod scale;

use label::ink;
use layout::{SheetLayout, frame_of};
use scale::Scaler;

pub(super) use label::FrameLabel;

/// Behind the labels and between the tiles. Dark, and no picture's black.
const PAGE: [u8; 4] = [48, 48, 48, 255];
const INK: [u8; 4] = [255, 255, 255, 255];

/// The size in pixels of a sheet of `tiles` tiles for a video at `resolution`,
/// which is one a capture can have.
pub(super) fn page_size(tiles: u32, resolution: [u32; 2]) -> [u32; 2] {
    SheetLayout::new(tiles, resolution).size()
}

/// A sheet being filled. It holds the page and never a whole frame.
pub(super) struct ContactSheet {
    layout: SheetLayout,
    scaler: Scaler,
    /// How many frames the video has, and how many of them get a tile.
    frames: u32,
    tiles: u32,
    /// The next frame to come and the next tile to fill.
    frame: u32,
    tile: u32,
    rgba: Vec<u8>,
}

impl ContactSheet {
    /// For a video of `frames` at `resolution`: `most_tiles` tiles, or one for
    /// each frame of a shorter video.
    pub(super) fn new(frames: u32, most_tiles: u32, resolution: [u32; 2]) -> Self {
        let tiles = most_tiles.min(frames);
        let layout = SheetLayout::new(tiles, resolution);
        let [width, height] = layout.size().map(|side| side as usize);
        Self {
            layout,
            scaler: Scaler::new(resolution, layout.picture()),
            frames,
            tiles,
            frame: 0,
            tile: 0,
            rgba: PAGE.repeat(width * height),
        }
    }

    /// Shows the video's next frame if it is one that gets a tile.
    pub(super) fn show(&mut self, label: FrameLabel, frame: &[u8]) {
        let wanted =
            self.tile < self.tiles && self.frame == frame_of(self.tile, self.tiles, self.frames);
        self.frame += 1;
        if !wanted {
            return;
        }
        let page_width = self.layout.size()[0];
        let at = |[x, y]: [u32; 2]| (y as usize * page_width as usize + x as usize) * 4;
        let [left, top] = self.layout.picture_corner(self.tile);
        self.scaler.scale(frame, |y, row| {
            self.rgba[at([left, top + y])..][..row.len()].copy_from_slice(row);
        });
        let [left, top] = self.layout.label_corner(self.tile);
        for [x, y] in ink(label) {
            self.rgba[at([left + x, top + y])..][..INK.len()].copy_from_slice(&INK);
        }
        self.tile += 1;
    }

    /// The page's size in pixels.
    pub(super) fn size(&self) -> [u32; 2] {
        self.layout.size()
    }

    /// The page, as tightly packed RGBA8.
    pub(super) fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::label::LABEL_HEIGHT;
    use super::layout::TILE_WIDTH;
    use super::*;

    pub(in super::super) const RESOLUTION: [u32; 2] = [16, 12];

    /// A frame of one colour, its place in the video.
    pub(in super::super) fn frame(place: u32) -> Vec<u8> {
        let [_, _, high, low] = place.to_be_bytes();
        [high, low, 7, 255].repeat((RESOLUTION[0] * RESOLUTION[1]) as usize)
    }

    /// Frames as a slow span has them: `factor` of them to a tick.
    fn sheet(frames: u32, most_tiles: u32, factor: u32) -> ContactSheet {
        let mut sheet = ContactSheet::new(frames, most_tiles, RESOLUTION);
        for place in 0..frames {
            let past = place % factor;
            let label = FrameLabel {
                tick: 60 + place / factor,
                past: (past > 0).then_some((past, factor)),
            };
            sheet.show(label, &frame(place));
        }
        sheet
    }

    /// The place in the video of each tile's frame, and the tile's label. Fails
    /// unless the frame alone covers the tile's whole picture.
    pub(in super::super) fn tiles(sheet: &ContactSheet) -> Vec<(u32, String)> {
        let page_width = sheet.size()[0];
        let pixel = |x: u32, y: u32| &sheet.rgba[((y * page_width + x) * 4) as usize..][..4];
        (0..sheet.tiles)
            .map(|tile| {
                let [left, top] = sheet.layout.picture_corner(tile);
                let [width, height] = sheet.layout.picture();
                let shown = pixel(left, top);
                for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
                    assert_eq!(pixel(left + x, top + y), shown, "tile {tile} at {x}, {y}");
                }
                let [left, top] = sheet.layout.label_corner(tile);
                let ink: Vec<[u32; 2]> = (0..LABEL_HEIGHT)
                    .flat_map(|y| (0..TILE_WIDTH).map(move |x| [x, y]))
                    .filter(|[x, y]| pixel(left + x, top + y) == INK)
                    .collect();
                let place = u32::from(shown[0]) * 256 + u32::from(shown[1]);
                (place, label::tests::read(&ink))
            })
            .collect()
    }

    #[test]
    fn a_tile_of_a_frame_between_ticks_names_the_fraction() {
        let labels: Vec<String> = tiles(&sheet(9, 9, 4))
            .into_iter()
            .map(|(_, label)| label)
            .collect();
        assert_eq!(
            labels,
            [
                "60", "60 1/4", "60 2/4", "60 3/4", "61", "61 1/4", "61 2/4", "61 3/4", "62"
            ]
        );
    }

    #[test]
    fn a_video_shorter_than_the_sheet_gets_one_tile_for_each_frame() {
        let shown: Vec<u32> = tiles(&sheet(5, 24, 1))
            .into_iter()
            .map(|(place, _)| place)
            .collect();
        assert_eq!(shown, [0, 1, 2, 3, 4]);
    }
}
