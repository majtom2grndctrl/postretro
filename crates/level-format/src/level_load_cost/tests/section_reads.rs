//! Prices read back from a built file.

use super::*;
use crate::lightmap::{IRRADIANCE_FORMAT_BC6H, LightmapBlock, LightmapSection};
use crate::map_entity::MapEntitySection;
use crate::octahedral::irradiance_atlas_array_layout;
use crate::sh_body::ShBodyPresence;
use crate::sh_volume::{OctahedralShProbe, OctahedralShVolumeSection};
use crate::texture_names::TextureNamesSection;
use crate::{SectionBlob, SectionId, read_container, write_prl};

fn prl(sections: Vec<(SectionId, Vec<u8>)>) -> Vec<u8> {
    let blobs: Vec<SectionBlob> = sections
        .into_iter()
        .map(|(section, data)| SectionBlob {
            section_id: section as u32,
            version: 1,
            data,
        })
        .collect();
    let mut file = Vec::new();
    write_prl(&mut file, &blobs).unwrap();
    file
}

fn read(file: &[u8]) -> LevelLoadSections {
    let meta = read_container(&mut &file[..]).unwrap();
    LevelLoadSections::from_prl(file, &meta).unwrap()
}

/// One brick of valid probes, each with its own stored tile.
fn volume() -> OctahedralShVolumeSection {
    let mut section = OctahedralShVolumeSection::placeholder();
    let layout = irradiance_atlas_array_layout([64, 1, 1], section.tile_dimension, 2048).unwrap();
    section.grid_dimensions = [4, 4, 4];
    section.atlas_dimensions = [layout.atlas_width, layout.atlas_height];
    section.layer_count = layout.layer_count;
    section.tiles_per_layer = layout.tiles_per_layer;
    section.atlas_tiles_per_row = layout.atlas_tiles_per_row;
    section.probes = vec![
        OctahedralShProbe {
            validity: 1,
            ..OctahedralShProbe::default()
        };
        64
    ];
    let blocks = layout.atlas_width.div_ceil(4) * layout.atlas_height.div_ceil(4);
    section.compact_atlas = vec![0; (blocks * layout.layer_count * 16) as usize];
    section
}

fn lightmap_section() -> LightmapSection {
    let header = LightmapSection::empty(2).header();
    let plane = |len: Option<u64>| vec![0; len.unwrap() as usize];
    LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        mode: Default::default(),
        blocks: vec![LightmapBlock::coded(
            0,
            64,
            64,
            Default::default(),
            &plane(header.irradiance_len(64, 64)),
            &plane(header.direction_len(64, 64)),
        )],
    }
}

#[test]
fn a_built_file_prices_as_its_sections_do() {
    let geometry = geometry(4, 6);
    let names = TextureNamesSection {
        names: vec!["a".to_owned()],
    };
    let keys = TextureCacheKeysSection {
        keys: vec![BUNDLE_KEY],
    };
    let entities = MapEntitySection {
        entries: vec![entity("player_spawn", &[])],
    };
    let volume = volume();
    let lightmap = lightmap_section();
    let file = prl(vec![
        (SectionId::Geometry, geometry.to_bytes()),
        (SectionId::TextureNames, names.to_bytes()),
        (SectionId::TextureCacheKeys, keys.to_bytes()),
        (SectionId::MapEntity, entities.to_bytes()),
        (SectionId::OctahedralShVolume, volume.to_bytes()),
        (SectionId::Lightmap, lightmap.to_bytes()),
    ]);
    let index = lightmap.index();
    let direct = LevelLoad {
        geometry: (&geometry).into(),
        world_textures: names.names.len(),
        texture_keys: Some(&keys),
        models: LevelModels::Placed(&entities.entries),
        sh: Some(ShLoad::Whole(WholeShLoad::of_sections(
            &volume, None, None, None, None,
        ))),
        lightmap: Some(LightmapLoad {
            lightmap: &index,
            shadowmask: None,
            streamed: false,
        }),
        ..LevelLoad::default()
    };
    let cost = price(&read(&file).load());
    assert_eq!(cost, price(&direct));
    assert!(cost.is_lower_bound());
    assert!(cost.bytes(LoadTerm::Lightmap) > 6 * 1024 * 1024);
    assert!(cost.bytes(LoadTerm::ShVolumes) > volume.compact_atlas.len() as u64);
}

// A streamed level is packed with its volume bodies omitted: no decoder of a
// whole section can read them.
#[test]
fn a_streamed_file_prices_from_its_volume_header_alone() {
    let volume = volume();
    let file = prl(vec![
        (
            SectionId::OctahedralShVolume,
            volume
                .try_to_bytes_with_body(ShBodyPresence::Omitted)
                .unwrap(),
        ),
        (SectionId::DirectShVolume, Vec::new()),
        (SectionId::ClusterDirectory, Vec::new()),
        (SectionId::ClusterShPayloads, Vec::new()),
    ]);
    assert_eq!(
        read(&file).load().sh,
        Some(ShLoad::Streamed(StreamedShLoad {
            grid_dimensions: [4, 4, 4],
            direct: true,
            animated_direct: false,
        }))
    );
}

#[test]
fn a_lightmap_streams_only_beside_portals_and_cell_residency() {
    let streamed = |extra: &[SectionId]| {
        let mut sections = vec![(SectionId::Lightmap, lightmap_section().to_bytes())];
        sections.extend(extra.iter().map(|&section| (section, Vec::new())));
        read(&prl(sections)).load().lightmap.unwrap().streamed
    };
    assert!(!streamed(&[]));
    assert!(!streamed(&[SectionId::Portals]));
    assert!(!streamed(&[SectionId::CellResidencySet]));
    assert!(streamed(&[SectionId::Portals, SectionId::CellResidencySet]));
}
