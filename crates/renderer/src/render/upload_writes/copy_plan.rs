// How one texture write becomes staged copies: whole images a block at a time, an image larger than a block by its rows, every row padded to the copy pitch.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use std::ops::Range;

/// Staged rows start at, and are padded to, this many bytes: the pitch a
/// buffer-to-texture copy needs, and a multiple of every texel block's size.
const ROW_ALIGNMENT: u64 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64;

/// A texture write's texels, counted in block rows. An image is one array
/// layer, or one depth slice of a 3D texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WriteShape {
    /// Bytes of one image's row of texel blocks.
    pub(super) row_bytes: u64,
    /// Rows of texel blocks in one image.
    pub(super) rows: u32,
    pub(super) images: u32,
}

/// Where a write's rows lie in its caller's bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SourceLayout {
    pub(super) offset: u64,
    pub(super) bytes_per_row: u64,
    pub(super) rows_per_image: u32,
}

/// The part of a write one copy carries: whole images, or rows of one image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) first_image: u32,
    pub(super) images: u32,
    pub(super) first_row: u32,
    pub(super) rows: u32,
}

impl WriteShape {
    /// `size` texels of `format`; `None` for a write of nothing, or a format
    /// no copy takes.
    pub(super) fn of(
        format: wgpu::TextureFormat,
        aspect: wgpu::TextureAspect,
        size: wgpu::Extent3d,
    ) -> Option<Self> {
        let (block_width, block_height) = format.block_dimensions();
        let block_bytes = format.block_copy_size(Some(aspect))?;
        let shape = Self {
            row_bytes: u64::from(size.width.div_ceil(block_width)) * u64::from(block_bytes),
            rows: size.height.div_ceil(block_height),
            images: size.depth_or_array_layers,
        };
        (shape.row_bytes > 0 && shape.rows > 0 && shape.images > 0).then_some(shape)
    }

    /// Bytes from one staged row to the next.
    pub(super) fn staged_row_bytes(&self) -> u64 {
        self.row_bytes.next_multiple_of(ROW_ALIGNMENT)
    }

    /// Bytes `piece` takes in staging.
    pub(super) fn staged_bytes(&self, piece: Piece) -> u64 {
        self.staged_row_bytes() * u64::from(piece.rows) * u64::from(piece.images)
    }

    /// The write as pieces of at most `block_bytes` staged, in texel order:
    /// as many whole images as fit, or, for an image larger than that, as
    /// many of its rows. Images stay whole wherever they can, since wgpu
    /// clears a new image before the first copy that covers only part of it.
    pub(super) fn pieces(self, block_bytes: u64) -> impl Iterator<Item = Piece> {
        let block_rows = (block_bytes / self.staged_row_bytes()).max(1);
        let images = (block_rows / u64::from(self.rows)).min(u64::from(self.images)) as u32;
        let (images, rows) = match images {
            0 => (1, block_rows as u32),
            images => (images, self.rows),
        };
        (0..self.images)
            .step_by(images as usize)
            .flat_map(move |first_image| {
                (0..self.rows)
                    .step_by(rows as usize)
                    .map(move |first_row| Piece {
                        first_image,
                        images: images.min(self.images - first_image),
                        first_row,
                        rows: rows.min(self.rows - first_row),
                    })
            })
    }

    /// Bytes the caller must hold for the write to read, from the start.
    pub(super) fn source_bytes(&self, source: SourceLayout) -> u64 {
        source.row_start(self.images - 1, self.rows - 1) + self.row_bytes
    }

    /// `piece`'s runs: each one's offset in its staged bytes, and the
    /// caller's bytes that go there. A row each, or an image's rows as one
    /// where the caller already pads them as staging does.
    pub(super) fn runs(
        self,
        source: SourceLayout,
        piece: Piece,
    ) -> impl Iterator<Item = (usize, Range<usize>)> {
        let pitch = self.staged_row_bytes();
        let (runs, run_rows) = if source.bytes_per_row == pitch {
            (1, piece.rows)
        } else {
            (piece.rows, 1)
        };
        let run_bytes = pitch * u64::from(run_rows - 1) + self.row_bytes;
        (0..piece.images).flat_map(move |image| {
            (0..runs).map(move |run| {
                let staged = pitch * (u64::from(image) * u64::from(piece.rows) + u64::from(run));
                let from = source.row_start(piece.first_image + image, piece.first_row + run);
                (staged as usize, from as usize..(from + run_bytes) as usize)
            })
        })
    }
}

impl SourceLayout {
    /// `layout`, its row and image strides tight where it names none, as
    /// `Queue::write_texture` reads it.
    pub(super) fn of(layout: &wgpu::TexelCopyBufferLayout, shape: WriteShape) -> Self {
        Self {
            offset: layout.offset,
            bytes_per_row: layout.bytes_per_row.map_or(shape.row_bytes, u64::from),
            rows_per_image: layout.rows_per_image.unwrap_or(shape.rows),
        }
    }

    fn row_start(&self, image: u32, row: u32) -> u64 {
        self.offset
            + (u64::from(image) * u64::from(self.rows_per_image) + u64::from(row))
                * self.bytes_per_row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: u64 = 4096;

    fn shape(row_bytes: u64, rows: u32, images: u32) -> WriteShape {
        WriteShape {
            row_bytes,
            rows,
            images,
        }
    }

    /// Every piece fits a block, and together they cover each row of each
    /// image once, in order.
    fn assert_covers(shape: WriteShape) -> Vec<Piece> {
        let pieces: Vec<Piece> = shape.pieces(BLOCK).collect();
        let covered: Vec<(u32, u32)> = pieces
            .iter()
            .flat_map(|piece| {
                (0..piece.images).flat_map(move |image| {
                    (0..piece.rows)
                        .map(move |row| (piece.first_image + image, piece.first_row + row))
                })
            })
            .collect();
        let every: Vec<(u32, u32)> = (0..shape.images)
            .flat_map(|image| (0..shape.rows).map(move |row| (image, row)))
            .collect();
        assert_eq!(covered, every, "{shape:?}");
        for &piece in &pieces {
            assert!(shape.staged_bytes(piece) <= BLOCK, "{shape:?} {piece:?}");
        }
        pieces
    }

    #[test]
    fn a_write_of_one_block_stays_whole_and_one_row_more_splits() {
        assert_eq!(assert_covers(shape(256, 16, 1)).len(), 1);
        let split = assert_covers(shape(256, 17, 1));
        assert_eq!(
            split.iter().map(|piece| piece.rows).collect::<Vec<_>>(),
            [16, 1]
        );
        // One tight byte more takes a second pitch a row.
        assert_eq!(assert_covers(shape(257, 16, 1)).len(), 2);
    }

    #[test]
    fn images_that_fit_go_whole_and_only_a_larger_one_splits_by_rows() {
        // 1536 staged bytes an image: two a block, never a third in part.
        let whole = assert_covers(shape(200, 6, 5));
        assert_eq!(
            whole
                .iter()
                .map(|piece| (piece.images, piece.rows))
                .collect::<Vec<_>>(),
            [(2, 6), (2, 6), (1, 6)]
        );
        let rows = assert_covers(shape(256, 20, 2));
        assert_eq!(
            rows.iter()
                .map(|piece| (piece.first_image, piece.rows))
                .collect::<Vec<_>>(),
            [(0, 16), (0, 4), (1, 16), (1, 4)]
        );
    }

    #[test]
    fn a_compressed_write_counts_block_rows() {
        let extent = |width, height, depth_or_array_layers| wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers,
        };
        let all = wgpu::TextureAspect::All;
        let bc6h = wgpu::TextureFormat::Bc6hRgbUfloat;
        assert_eq!(
            WriteShape::of(bc6h, all, extent(64, 12, 2)),
            Some(shape(256, 3, 2))
        );
        // A mip below a block is written at its physical size: one block.
        assert_eq!(
            WriteShape::of(bc6h, all, extent(4, 4, 1)),
            Some(shape(16, 1, 1))
        );
        assert_eq!(WriteShape::of(bc6h, all, extent(4, 0, 1)), None);
    }

    #[test]
    fn runs_read_the_callers_strides_and_land_on_the_staged_pitch() {
        let shape = shape(10, 2, 2);
        let source = SourceLayout {
            offset: 5,
            bytes_per_row: 12,
            rows_per_image: 3,
        };
        let piece = shape.pieces(BLOCK).next().unwrap();
        assert_eq!(
            shape.runs(source, piece).collect::<Vec<_>>(),
            [(0, 5..15), (256, 17..27), (512, 41..51), (768, 53..63)]
        );
        assert_eq!(shape.source_bytes(source), 63);
    }

    #[test]
    fn rows_already_at_the_staged_pitch_copy_as_one_run_an_image() {
        let shape = shape(250, 3, 2);
        let source = SourceLayout {
            offset: 0,
            bytes_per_row: 256,
            rows_per_image: 3,
        };
        let piece = shape.pieces(BLOCK).next().unwrap();
        assert_eq!(
            shape.runs(source, piece).collect::<Vec<_>>(),
            [(0, 0..762), (768, 768..1530)]
        );
        assert_eq!(shape.source_bytes(source), 1530, "the last row is tight");
    }
}
