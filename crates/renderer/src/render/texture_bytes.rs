// Requested bytes of a texture: every mip, by format blocks, times layers and samples.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

/// A texture's requested bytes, and whether they rest on an assumed texel
/// size rather than the format's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TextureBytes {
    pub bytes: u64,
    pub assumed: bool,
}

/// Sums every mip level by hand. `wgpu`'s own footprint helper covers one mip
/// and is unimplemented on some formats.
///
/// Per mip: blocks across × blocks down × block bytes × depth (3D only).
/// The sum is then × array layers (2D) × sample count. A block-compressed
/// mip smaller than a block still costs one whole block.
pub(crate) fn texture_bytes(desc: &wgpu::TextureDescriptor) -> TextureBytes {
    let (block_width, block_height) = desc.format.block_dimensions();
    let (block_bytes, assumed) = block_bytes(desc.format);
    let is_3d = desc.dimension == wgpu::TextureDimension::D3;
    let layers = if is_3d {
        1
    } else {
        u64::from(desc.size.depth_or_array_layers)
    };
    let mut per_layer = 0u64;
    for level in 0..desc.mip_level_count {
        let width = (desc.size.width >> level).max(1);
        let height = (desc.size.height >> level).max(1);
        let depth = if is_3d {
            (desc.size.depth_or_array_layers >> level).max(1)
        } else {
            1
        };
        let blocks_across = u64::from(width.div_ceil(block_width));
        let blocks_down = u64::from(height.div_ceil(block_height));
        per_layer += blocks_across * blocks_down * u64::from(block_bytes) * u64::from(depth);
    }
    TextureBytes {
        bytes: per_layer * layers * u64::from(desc.sample_count),
        assumed,
    }
}

/// [`texture_bytes`] of a texture that already exists, read from its own
/// shape: every mip, layer and sample it was created with.
pub(crate) fn texture_resource_bytes(texture: &wgpu::Texture) -> TextureBytes {
    texture_bytes(&wgpu::TextureDescriptor {
        label: None,
        size: texture.size(),
        mip_level_count: texture.mip_level_count(),
        sample_count: texture.sample_count(),
        dimension: texture.dimension(),
        format: texture.format(),
        usage: texture.usage(),
        view_formats: &[],
    })
}

/// Bytes per texel block, and whether that size is assumed.
///
/// `block_copy_size(None)` is `None` for formats with no fixed copy size:
/// - `Depth24Plus` is assumed 4 B (24-bit depth in a 32-bit word).
/// - `Depth24PlusStencil8` is assumed 4 B depth + 1 B stencil.
/// - Other combined depth-stencil formats (`Depth32FloatStencil8`) sum their
///   aspects' sizes, which wgpu states exactly.
/// - Multi-planar video formats sum their planes at full resolution and are
///   flagged assumed: subsampled chroma makes that an over-count. The
///   renderer creates none today.
fn block_bytes(format: wgpu::TextureFormat) -> (u32, bool) {
    if let Some(bytes) = format.block_copy_size(None) {
        return (bytes, false);
    }
    match format {
        wgpu::TextureFormat::Depth24Plus => (4, true),
        wgpu::TextureFormat::Depth24PlusStencil8 => (4 + 1, true),
        _ => {
            let planar = format.planes().is_some();
            let aspects: &[wgpu::TextureAspect] = if planar {
                &[
                    wgpu::TextureAspect::Plane0,
                    wgpu::TextureAspect::Plane1,
                    wgpu::TextureAspect::Plane2,
                ]
            } else {
                &[
                    wgpu::TextureAspect::DepthOnly,
                    wgpu::TextureAspect::StencilOnly,
                ]
            };
            let bytes = aspects
                .iter()
                .filter_map(|aspect| format.block_copy_size(Some(*aspect)))
                .sum();
            (bytes, planar || bytes == 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(
        format: wgpu::TextureFormat,
        dimension: wgpu::TextureDimension,
        size: (u32, u32, u32),
        mips: u32,
        samples: u32,
    ) -> wgpu::TextureDescriptor<'static> {
        wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: size.2,
            },
            mip_level_count: mips,
            sample_count: samples,
            dimension,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }
    }

    fn exact(bytes: u64) -> TextureBytes {
        TextureBytes {
            bytes,
            assumed: false,
        }
    }

    #[test]
    fn texture_bytes_count_mips_layers_and_bc_blocks() {
        use wgpu::TextureDimension::{D2, D3};
        use wgpu::TextureFormat as F;

        // One mip, one layer: width × height × texel bytes.
        assert_eq!(
            texture_bytes(&desc(F::Rgba8Unorm, D2, (64, 32, 1), 1, 1)),
            exact(64 * 32 * 4)
        );

        // Full mip chain on a non-square texture: each level halves, floored
        // at 1 on the short side.
        let levels: [(u64, u64); 7] = [(64, 16), (32, 8), (16, 4), (8, 2), (4, 1), (2, 1), (1, 1)];
        let chain = levels.iter().map(|(w, h)| w * h).sum::<u64>();
        assert_eq!(
            texture_bytes(&desc(F::R8Unorm, D2, (64, 16, 1), 7, 1)),
            exact(chain)
        );

        // Array layers multiply the whole chain.
        assert_eq!(
            texture_bytes(&desc(F::Rgba16Float, D2, (8, 8, 6), 2, 1)),
            exact(((8 * 8) + (4 * 4)) * 8 * 6)
        );

        // A 3D texture's depth halves per mip with its width and height; it
        // is not an array layer count.
        assert_eq!(
            texture_bytes(&desc(F::R32Float, D3, (8, 8, 4), 3, 1)),
            exact(
                [(8, 8, 4), (4, 4, 2), (2, 2, 1)]
                    .iter()
                    .map(|(w, h, d)| w * h * d)
                    .sum::<u64>()
                    * 4
            )
        );

        // BC1 (8 B per 4×4 block) at 10×6: 3×2 blocks at mip 0; 5×3 at mip 1
        // is 2×1 blocks; 2×1 at mip 2 still costs one whole block.
        assert_eq!(
            texture_bytes(&desc(F::Bc1RgbaUnorm, D2, (10, 6, 1), 3, 1)),
            exact((3 * 2 + 2 + 1) * 8)
        );

        // BC7 (16 B per block), two layers, chain to 1×1.
        assert_eq!(
            texture_bytes(&desc(F::Bc7RgbaUnormSrgb, D2, (16, 16, 2), 5, 1)),
            exact((16 + 4 + 1 + 1 + 1) * 16 * 2)
        );

        // MSAA multiplies by the sample count.
        assert_eq!(
            texture_bytes(&desc(F::Bgra8UnormSrgb, D2, (20, 10, 1), 1, 4)),
            exact(20 * 10 * 4 * 4)
        );

        // Exactly sized depth formats.
        assert_eq!(
            texture_bytes(&desc(F::Depth32Float, D2, (16, 16, 1), 1, 1)),
            exact(16 * 16 * 4)
        );
        assert_eq!(
            texture_bytes(&desc(F::Depth32FloatStencil8, D2, (16, 16, 1), 1, 1)),
            exact(16 * 16 * 5)
        );

        // The two unsized depth formats carry stated, assumed sizes.
        assert_eq!(
            texture_bytes(&desc(F::Depth24Plus, D2, (16, 16, 1), 1, 1)),
            TextureBytes {
                bytes: 16 * 16 * 4,
                assumed: true,
            }
        );
        assert_eq!(
            texture_bytes(&desc(F::Depth24PlusStencil8, D2, (16, 16, 1), 1, 4)),
            TextureBytes {
                bytes: 16 * 16 * 5 * 4,
                assumed: true,
            }
        );
    }

    // The residency rows' former single-mip helper counted these; the
    // whole-resource math agrees on one mip and sums a chain per layer.
    #[test]
    fn texture_bytes_match_the_residency_counts_they_replaced() {
        use wgpu::TextureDimension::D2;
        use wgpu::TextureFormat as F;

        // Whole BC blocks: ceil(5/4) × ceil(7/4) blocks × 2 layers × 16 B.
        for format in [F::Bc6hRgbUfloat, F::Bc5RgUnorm] {
            assert_eq!(
                texture_bytes(&desc(format, D2, (5, 7, 2), 1, 1)),
                exact(2 * 2 * 2 * 16)
            );
        }
        for (format, texel) in [(F::Rgba16Float, 8), (F::Rgba8Unorm, 4), (F::Rg8Unorm, 2)] {
            assert_eq!(
                texture_bytes(&desc(format, D2, (5, 7, 2), 1, 1)),
                exact(5 * 7 * 2 * texel)
            );
        }
        // A probe colour array's chain: BC6H 16², 8², 4² are 16, 4 and 1
        // blocks per layer; layers stay.
        assert_eq!(
            texture_bytes(&desc(F::Bc6hRgbUfloat, D2, (16, 16, 3), 3, 1)),
            exact((16 + 4 + 1) * 3 * 16)
        );
    }
}
