// A sky image as the section stores it, and decoded: lossless texels, checked before they allocate.
// See: context/lib/resource_management.md §4.9

use std::ops::Range;
use std::sync::Arc;

use crate::coded_plane::{BlockCodec, decode_plane_from, encode_plane};

use super::MAX_SKY_IMAGE_SIDE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SkyImageFormat {
    /// RGBA8, sRGB: a layer's paint, or its glow.
    Colour,
    /// RG8: a normal's image right and image down.
    Normal,
    /// R8: 0 first, [`super::ORDER_LAST`] last, [`super::ORDER_OUTSIDE`]
    /// outside the effect.
    Order,
}

impl SkyImageFormat {
    pub const fn texel_bytes(self) -> usize {
        match self {
            Self::Colour => 4,
            Self::Normal => 2,
            Self::Order => 1,
        }
    }

    /// What an image this size decodes to. No side a `u32` holds overflows it.
    pub fn decoded_bytes(self, width: u32, height: u32) -> u64 {
        u64::from(width) * u64::from(height) * self.texel_bytes() as u64
    }

    pub(super) const fn as_u8(self) -> u8 {
        match self {
            Self::Colour => 0,
            Self::Normal => 1,
            Self::Order => 2,
        }
    }

    pub(super) const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Colour),
            1 => Some(Self::Normal),
            2 => Some(Self::Order),
            _ => None,
        }
    }
}

/// Tightly packed texels, row 0 at the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkyImage {
    pub format: SkyImageFormat,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

impl SkyImage {
    /// The texel at `x`, `y`, both inside the image.
    pub fn texel(&self, x: u32, y: u32) -> &[u8] {
        let size = self.format.texel_bytes();
        let at = (y as usize * self.width as usize + x as usize) * size;
        &self.bytes[at..at + size]
    }
}

/// A run of a buffer that several images may share, so reading a section
/// copies no image out of it.
#[derive(Clone)]
pub struct StoredBytes {
    buffer: Arc<Vec<u8>>,
    range: Range<usize>,
}

impl StoredBytes {
    /// `range` of `buffer`, which must hold it.
    pub(super) fn of(buffer: &Arc<Vec<u8>>, range: Range<usize>) -> Self {
        debug_assert!(range.end <= buffer.len());
        Self {
            buffer: Arc::clone(buffer),
            range,
        }
    }
}

impl From<Vec<u8>> for StoredBytes {
    fn from(bytes: Vec<u8>) -> Self {
        let range = 0..bytes.len();
        Self {
            buffer: Arc::new(bytes),
            range,
        }
    }
}

impl std::ops::Deref for StoredBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.buffer[self.range.clone()]
    }
}

impl PartialEq for StoredBytes {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl std::fmt::Debug for StoredBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} stored bytes", self.len())
    }
}

/// One entry of the image table, as written: nothing about its bytes has been
/// checked but that the section holds them.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredSkyImage {
    pub format: SkyImageFormat,
    pub width: u16,
    pub height: u16,
    /// [`BlockCodec`]'s wire value, unread until the image is decoded.
    pub codec: u32,
    pub stored: StoredBytes,
}

/// Why an image cannot be used. The layers that name it lose it as they would
/// a missing one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ImageDamage(String);

impl StoredSkyImage {
    /// `image` stored under `codec`. Both sides must be within
    /// [`MAX_SKY_IMAGE_SIDE`].
    pub fn encode(image: &SkyImage, codec: BlockCodec) -> Self {
        debug_assert!(image.width.max(image.height) <= MAX_SKY_IMAGE_SIDE);
        Self {
            format: image.format,
            width: image.width as u16,
            height: image.height as u16,
            codec: codec.as_u32(),
            stored: encode_plane(codec, &image.bytes).into(),
        }
    }

    /// What it says it decodes to.
    pub fn decoded_bytes(&self) -> u64 {
        self.format
            .decoded_bytes(self.width.into(), self.height.into())
    }

    /// Its texels. The declared size is checked against the side limit and
    /// against what the stored bytes can decode to before anything that size
    /// is allocated.
    pub fn decode(&self) -> Result<SkyImage, ImageDamage> {
        let (width, height) = (u32::from(self.width), u32::from(self.height));
        if width == 0 || height == 0 || width.max(height) > MAX_SKY_IMAGE_SIDE {
            return Err(ImageDamage(format!(
                "its size is {width} by {height}; a side is 1 to {MAX_SKY_IMAGE_SIDE} texels"
            )));
        }
        let codec = BlockCodec::from_u32(self.codec)
            .ok_or_else(|| ImageDamage(format!("its codec {} is unknown", self.codec)))?;
        let bytes = decode_plane_from(codec, &self.stored, self.decoded_bytes() as usize)
            .map_err(ImageDamage)?;
        Ok(SkyImage {
            format: self.format,
            width,
            height,
            bytes,
        })
    }
}
