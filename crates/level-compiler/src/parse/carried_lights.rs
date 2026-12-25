// Dynamic lights carried by movers: grouped carriers filled in, then bound.
// See: context/lib/build_pipeline.md §Custom FGD

use super::assemblies::{AssemblyMembers, assembly_reference};
use super::kinematic_movers::PendingKinematicMover;
use crate::map_data::{LightType, MapAssembly, MapKinematicMover, MapLight};
use crate::name_scope::{GroupId, GroupTree, Lookup, NameTable};

/// Fill eligible dynamic-light carrier names from unambiguous editor assemblies.
///
/// This deliberately stops at the canonical carrier name. The existing resolver
/// below remains the only place that derives offsets, applies degradation, and
/// constructs carried-light links.
pub(super) fn synthesize_grouped_light_carriers(
    assemblies: &[MapAssembly],
    assembly_members: &[AssemblyMembers],
    pending_movers: &[PendingKinematicMover],
    lights: &mut [MapLight],
) {
    debug_assert_eq!(assemblies.len(), assembly_members.len());

    for (assembly, members) in assemblies.iter().zip(assembly_members) {
        let eligible_light_indices: Vec<usize> = members
            .light_indices
            .iter()
            .copied()
            .filter(|&index| {
                let light = &lights[index];
                light.is_dynamic && !light.bake_only && light.carrier.is_empty()
            })
            .collect();

        match members.pending_mover_indices.as_slice() {
            [] => {}
            [mover_index] => {
                let mover = &pending_movers[*mover_index];
                if mover.name.is_empty() {
                    if !eligible_light_indices.is_empty() {
                        log::warn!(
                            "[Compiler] group `{}` ({}) contains an eligible dynamic light but its only kinematic_mover has no name; grouped carry needs a named mover",
                            assembly.provenance,
                            assembly_reference(assembly),
                        );
                    }
                    continue;
                }

                for &light_index in &members.light_indices {
                    let light = &lights[light_index];
                    let names_another_mover = light.is_dynamic
                        && !light.bake_only
                        && !light.carrier.is_empty()
                        && light.carrier != mover.name
                        && pending_movers
                            .iter()
                            .any(|other| other.name == light.carrier);
                    if names_another_mover {
                        log::warn!(
                            "[Compiler] group `{}` ({}) contains a dynamic light with explicit carrier `{}` instead of its grouped kinematic_mover `{}`; explicit carrier wins",
                            assembly.provenance,
                            assembly_reference(assembly),
                            light.carrier,
                            mover.name,
                        );
                    }
                }

                for light_index in eligible_light_indices {
                    lights[light_index].carrier.clone_from(&mover.name);
                }
            }
            mover_indices => {
                if eligible_light_indices.is_empty() {
                    continue;
                }

                let movers = mover_indices
                    .iter()
                    .map(|&index| {
                        let mover = &pending_movers[index];
                        format!("`{}` (member {index})", mover.name)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                log::warn!(
                    "[Compiler] group `{}` ({}) contains eligible dynamic lights but multiple kinematic_movers {movers}; grouped carry is ambiguous",
                    assembly.provenance,
                    assembly_reference(assembly),
                );
            }
        }
    }
}

/// Resolve dynamic-light carrier names after all movers are available.
///
/// `light_groups` and `mover_groups` hold the innermost group around each light
/// and mover: a carrier name means the closest mover to its light.
///
/// Carrier bindings are presentation-only authoring, so malformed bindings warn
/// and leave the light unbound rather than failing the map build. Baked lights
/// cannot carry because their contribution is already fixed in the bake.
pub(super) fn resolve_carried_light_links(
    lights: &mut [MapLight],
    light_groups: &[Option<GroupId>],
    movers: &[MapKinematicMover],
    mover_groups: &[Option<GroupId>],
    groups: &GroupTree,
) -> Vec<crate::map_data::CarriedLightLink> {
    let mut names = NameTable::default();
    for (index, (mover, &group)) in movers.iter().zip(mover_groups).enumerate() {
        names.insert(groups, &mover.name, group, index);
    }
    let mut links = Vec::new();

    for (source_light_index, light) in lights.iter_mut().enumerate() {
        if light.carrier.is_empty() {
            continue;
        }

        if light.is_dynamic && light.bake_only {
            log::warn!(
                "[Compiler] dynamic bake-only light at {:?} ignores carrier `{}`; bake-only lights have no runtime presence and cannot be carried",
                light.origin,
                light.carrier,
            );
            light.carrier.clear();
            continue;
        }

        if !light.is_dynamic {
            log::warn!(
                "[Compiler] baked light at {:?} ignores carrier `{}`; baked lights cannot be carried",
                light.origin,
                light.carrier,
            );
            light.carrier.clear();
            continue;
        }

        let light_group = light_groups[source_light_index];
        let mover_index = match names.closest(groups, light_group, &light.carrier) {
            Lookup::Found(index) => index,
            Lookup::Missing => {
                log::warn!(
                    "[Compiler] dynamic light at {:?} carrier `{}` matches no kinematic_mover; leaving it unbound",
                    light.origin,
                    light.carrier,
                );
                continue;
            }
            Lookup::Ambiguous(matches) => {
                let matches = matches
                    .iter()
                    .map(|&index| {
                        let mover = &movers[index];
                        format!(
                            "`{}` (id {}) {}",
                            mover.name,
                            mover.mover_id,
                            groups.describe(mover_groups[index])
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                log::warn!(
                    "[Compiler] dynamic light at {:?} carrier `{}` is ambiguous; these kinematic_movers are equally close: {matches}; leaving it unbound",
                    light.origin,
                    light.carrier,
                );
                continue;
            }
        };
        let mover = &movers[mover_index];
        if let Some((own, other)) = groups.copies_between(light_group, mover_groups[mover_index]) {
            log::warn!(
                "[Compiler] dynamic light at {:?} carrier `{}` leaves {} for the kinematic_mover in its copy, {}; the light finds none in {}",
                light.origin,
                light.carrier,
                groups.label(own),
                groups.label(other),
                groups.label(own),
            );
        }

        if light.light_type == LightType::Spot && mover.spin_axis != [0.0; 3] {
            log::warn!(
                "[Compiler] dynamic spot light at {:?} carrier `{}` targets spinner-capable kinematic_mover `{}` (id {}); cone re-aim under rotation is deferred, carrying position only",
                light.origin,
                light.carrier,
                mover.name,
                mover.mover_id,
            );
        }

        let derived_offset = light.origin - mover.origin;
        let local_offset = derived_offset.to_array().map(|value| value as f32);
        if !local_offset.iter().all(|component| component.is_finite()) {
            log::warn!(
                "[Compiler] dynamic light at {:?} carrier `{}` produces local offset {derived_offset:?} outside the runtime f32 range; leaving it unbound",
                light.origin,
                light.carrier,
            );
            continue;
        }

        links.push(crate::map_data::CarriedLightLink {
            source_light_index,
            mover_id: mover.mover_id,
            local_offset,
        });
    }

    links
}
