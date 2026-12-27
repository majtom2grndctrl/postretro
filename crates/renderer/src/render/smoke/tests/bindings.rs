// Sheet layout entry and placeholder texel tests.

use super::super::bindings::sprite_sheet_bind_group_layout_entries;
use super::super::pass::{SPRITE_NORMAL_PLACEHOLDER_PIXEL, SPRITE_SPECULAR_PLACEHOLDER_PIXEL};

#[test]
fn sprite_sheet_layout_binds_filterable_d2_array_material_inputs() {
    let entries = sprite_sheet_bind_group_layout_entries();
    assert_eq!(entries.len(), 5);
    for (binding, entry) in [(0, &entries[0]), (3, &entries[3]), (4, &entries[4])] {
        assert_eq!(entry.binding, binding);
        assert!(matches!(
            entry.ty,
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            }
        ));
    }
    assert_eq!(entries[3].visibility, wgpu::ShaderStages::FRAGMENT);
    assert_eq!(entries[4].visibility, wgpu::ShaderStages::FRAGMENT);
}

#[test]
fn sprite_placeholder_pixels_encode_neutral_optional_material_inputs() {
    // These CPU bytes are uploaded into the one-layer D2-array views used
    // whenever a sprite collection lacks an optional material slot.
    assert_eq!(SPRITE_SPECULAR_PLACEHOLDER_PIXEL, [255]);
    assert_eq!(SPRITE_NORMAL_PLACEHOLDER_PIXEL, [128, 128, 255, 255]);
}
