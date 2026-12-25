//! Optional blocking-volume section: absent means none, malformed bytes fail the load.
//! See: context/lib/build_pipeline.md §PRL section IDs (BlockingVolumes, id 66)
use crate::prl::PrlLoadError;
use crate::prl_loader::section_validation_from_error;
use postretro_level_format::blocking_volumes::{BlockingVolumeRecord, BlockingVolumesSection};

pub(crate) fn decode_blocking_volumes(
    data: Option<Vec<u8>>,
) -> Result<Vec<BlockingVolumeRecord>, PrlLoadError> {
    match data {
        None => Ok(Vec::new()),
        Some(data) => BlockingVolumesSection::from_bytes(&data)
            .map(|section| section.volumes)
            .map_err(|error| section_validation_from_error("BlockingVolumes", error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{load_prl, prl_load_test_fixtures::write_prl_load_fixture};
    use postretro_level_format::blocking_volumes::BlockedBodies;
    use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentPlane};
    use postretro_level_format::{SectionBlob, SectionId};

    fn load(
        blobs: impl IntoIterator<Item = SectionBlob>,
        name: &str,
    ) -> Result<Vec<BlockingVolumeRecord>, String> {
        let path = write_prl_load_fixture(blobs, name);
        let result = load_prl(path.to_str().unwrap());
        std::fs::remove_file(path).unwrap();
        result
            .map(|world| world.blocking_volumes)
            .map_err(|error| error.to_string())
    }

    fn blob(data: Vec<u8>) -> SectionBlob {
        SectionBlob {
            section_id: SectionId::BlockingVolumes as u32,
            version: 1,
            data,
        }
    }

    fn volumes() -> Vec<BlockingVolumeRecord> {
        [BlockedBodies::NPCS, BlockedBodies::EVERYONE]
            .map(|blocks| BlockingVolumeRecord {
                blocks,
                brushes: vec![EnvironmentBrush {
                    aabb_min: [0.0; 3],
                    aabb_max: [1.0; 3],
                    planes: vec![
                        EnvironmentPlane {
                            normal: [1.0, 0.0, 0.0],
                            distance: 1.0
                        };
                        4
                    ],
                }],
            })
            .to_vec()
    }

    #[test]
    fn blocking_volumes_absent_section_loads_none() {
        let loaded = load([], "postretro_blocking_volumes_absent.prl").unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn blocking_volumes_section_loads_its_records_in_order() {
        let section = BlockingVolumesSection { volumes: volumes() };
        let loaded = load(
            [blob(section.to_bytes())],
            "postretro_blocking_volumes_present.prl",
        )
        .unwrap();
        assert_eq!(loaded, section.volumes);
    }

    #[test]
    fn blocking_volumes_malformed_section_fails_the_load_naming_the_fault() {
        let good = BlockingVolumesSection { volumes: volumes() }.to_bytes();
        let mut version = good.clone();
        version[0] = 9;
        let mut blocks = good.clone();
        blocks[6] = 4;
        let mut trailing = good.clone();
        trailing.push(0);
        let truncated = good[..good.len() - 1].to_vec();
        for (name, data, fault) in [
            ("version", version, "version 9"),
            ("empty", vec![1, 0, 0, 0, 0, 0], "record count is 0"),
            ("blocks", blocks, "volume 0 blocks mask 4"),
            ("trailing", trailing, "trailing bytes"),
            ("truncated", truncated, "volume 1 brush 0 plane count"),
        ] {
            let error = load(
                [blob(data)],
                &format!("postretro_blocking_volumes_{name}.prl"),
            )
            .unwrap_err();
            assert!(error.contains("BlockingVolumes"), "{name}: {error}");
            assert!(error.contains(fault), "{name}: {error}");
        }
    }
}
