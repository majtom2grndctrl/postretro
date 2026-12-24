//! Optional map-group section: absent means no recorded entity is in a group,
//! malformed bytes fail the load.
//! See: context/lib/build_pipeline.md §PRL section IDs (Assemblies, id 67)
use crate::prl::PrlLoadError;
use crate::prl_loader::section_validation_from_error;
use postretro_level_format::assemblies::{AssembliesSection, AssemblyTable};
use postretro_level_format::trigger_volumes::{TargetScope, TriggerVolumeRecord};

/// Decode the map's groups and hold them against the tables they point into:
/// every member must exist, and every trigger that keeps its command in its
/// own group must have one. `table_lengths` is in [`AssemblyTable`] order.
pub(crate) fn decode_assemblies(
    data: Option<Vec<u8>>,
    table_lengths: [usize; AssemblyTable::COUNT],
    triggers: &[TriggerVolumeRecord],
) -> Result<AssembliesSection, PrlLoadError> {
    let invalid = |message: String| PrlLoadError::SectionValidation {
        section: "Assemblies",
        message,
    };
    let section = match data {
        None => AssembliesSection::default(),
        Some(data) => AssembliesSection::from_bytes(&data)
            .map_err(|error| section_validation_from_error("Assemblies", error))?,
    };
    for member in &section.members {
        let length = table_lengths[member.table as usize];
        if member.position as usize >= length {
            return Err(invalid(format!(
                "a member is record {} of {:?}, which has {length}",
                member.position, member.table
            )));
        }
    }
    for (index, trigger) in triggers.iter().enumerate() {
        if trigger.target_scope == TargetScope::Group
            && section.group_of(AssemblyTable::Triggers, index).is_none()
        {
            return Err(invalid(format!(
                "trigger {index} (`{}`) keeps its command in its own group, but is in none",
                trigger.name
            )));
        }
    }
    if !section.assemblies.is_empty() {
        log::info!(
            "[PRL] Assemblies: {} group(s) holding {} entities",
            section.assemblies.len(),
            section.members.len()
        );
    }
    Ok(section)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{load_prl, prl_load_test_fixtures::write_prl_load_fixture};
    use postretro_level_format::assemblies::{AssemblyMember, AssemblyRecord};
    use postretro_level_format::trigger_volumes::TriggerVolumesSection;
    use postretro_level_format::{SectionBlob, SectionId};

    fn load(
        assemblies: Option<AssembliesSection>,
        target_scope: TargetScope,
        name: &str,
    ) -> Result<AssembliesSection, String> {
        let triggers = TriggerVolumesSection {
            triggers: vec![TriggerVolumeRecord {
                name: "button".to_owned(),
                tags: Vec::new(),
                aabb_min: [0.0; 3],
                aabb_max: [1.0; 3],
                activation: 1,
                target_tag: "door".to_owned(),
                command: 0,
                command_arg: String::new(),
                fire_mode: 1,
                rearm_ms: 0.0,
                enabled_on_spawn: true,
                on_fire: String::new(),
                on_exit: String::new(),
                target_scope,
            }],
        };
        let blob = |id: SectionId, data: Vec<u8>| SectionBlob {
            section_id: id as u32,
            version: 1,
            data,
        };
        let mut blobs = vec![blob(SectionId::TriggerVolumes, triggers.to_bytes())];
        if let Some(section) = assemblies {
            blobs.push(blob(SectionId::Assemblies, section.to_bytes()));
        }
        let path = write_prl_load_fixture(blobs, name);
        let result = load_prl(path.to_str().unwrap());
        std::fs::remove_file(path).unwrap();
        result
            .map(|world| world.assemblies)
            .map_err(|error| error.to_string())
    }

    fn one_group_holding(table: AssemblyTable, position: u32) -> AssembliesSection {
        AssembliesSection {
            assemblies: vec![AssemblyRecord {
                name: "blast_door".to_owned(),
                parent: None,
            }],
            members: vec![AssemblyMember {
                table,
                position,
                assembly: 0,
            }],
        }
    }

    #[test]
    fn an_absent_section_loads_as_no_groups() {
        let loaded = load(None, TargetScope::Map, "postretro_assemblies_absent.prl").unwrap();
        assert_eq!(loaded, AssembliesSection::default());
    }

    #[test]
    fn a_scoped_trigger_loads_with_its_group() {
        let section = one_group_holding(AssemblyTable::Triggers, 0);
        let loaded = load(
            Some(section.clone()),
            TargetScope::Group,
            "postretro_assemblies_scoped.prl",
        );
        assert_eq!(loaded.unwrap(), section);
    }

    #[test]
    fn a_scoped_trigger_in_no_group_fails_the_load() {
        let error = load(
            None,
            TargetScope::Group,
            "postretro_assemblies_ungrouped_scope.prl",
        )
        .unwrap_err();
        assert!(error.contains("trigger 0 (`button`)"), "{error}");
    }

    #[test]
    fn a_member_its_table_lacks_fails_the_load() {
        for (table, position) in [
            (AssemblyTable::Triggers, 1),
            (AssemblyTable::Movers, 0),
            (AssemblyTable::EmissiveVolumes, 0),
        ] {
            let error = load(
                Some(one_group_holding(table, position)),
                TargetScope::Map,
                "postretro_assemblies_out_of_range.prl",
            )
            .unwrap_err();
            assert!(error.contains(&format!("{table:?}")), "{error}");
        }
    }
}
