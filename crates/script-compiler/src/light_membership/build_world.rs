// What a level script's queries answer while `scripts-build` evaluates it: the
// lights, members and map groups `prl-build` handed over, in the shapes the
// runtime's `worldQuery` and `worldGroupQuery` give.
// See: context/lib/build_pipeline.md §Map groups · context/lib/scripting.md §12

use std::cell::RefCell;
use std::collections::BTreeSet;

use anyhow::{Result, anyhow};
use postretro_level_format::assemblies::AssemblyRecord;
use postretro_level_format::light_membership::{
    LightAnimationSnapshot, LightComponentSnapshot, LightTable, LightTableLight, MapMember,
    MapMemberKind,
};
use serde_json::{Map as JsonMap, Value as JsonValue, json};

use super::{MAP_MEMBER_ID_BASE, StubInventory};

/// Everything a build-side level query can answer.
pub(super) struct BuildWorld {
    lights: Vec<LightTableLight>,
    /// With their assigned build ids.
    members: Vec<(u32, MapMember)>,
    groups: Vec<AssemblyRecord>,
    unreached_groups: BTreeSet<String>,
    /// Names already warned about, so a loop warns once.
    warned: RefCell<BTreeSet<String>>,
}

impl BuildWorld {
    pub(super) fn new(light_table: &LightTable) -> Result<Self> {
        let members = light_table
            .map_members
            .iter()
            .enumerate()
            .map(|(ordinal, member)| {
                let id = u32::try_from(ordinal)
                    .ok()
                    .and_then(|ordinal| MAP_MEMBER_ID_BASE.checked_add(ordinal))
                    .ok_or_else(|| {
                        anyhow!("map member table has more members than the id range holds")
                    })?;
                Ok((id, member.clone()))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            lights: light_table.lights.clone(),
            members,
            groups: light_table.map_groups.clone(),
            unreached_groups: light_table.unreached_groups.iter().cloned().collect(),
            warned: RefCell::default(),
        })
    }

    /// Answer `worldQuery`. An unknown component name is the author's error.
    pub(super) fn query(
        &self,
        component: &str,
        tag: Option<&str>,
        map_group: Option<u32>,
        stubs: &StubInventory,
    ) -> std::result::Result<JsonValue, String> {
        let reaches = |tags: &[String], group: Option<u32>| {
            tag.is_none_or(|tag| tags.iter().any(|candidate| candidate == tag))
                && map_group.is_none_or(|around| self.holds(around, group))
        };
        match component {
            "light" => Ok(self
                .lights
                .iter()
                .filter(|light| reaches(&light.tags, light.map_group))
                .map(light_handle_json)
                .collect()),
            component if WORLD_QUERY_COMPONENTS.contains(&component) => {
                if let Some(kind) = MapMemberKind::from_component(component) {
                    return Ok(self
                        .members
                        .iter()
                        .filter(|(_, member)| {
                            member.kind == kind && reaches(&member.tags, member.map_group)
                        })
                        .map(|(id, member)| member_snapshot_json(*id, member))
                        .collect());
                }
                // A kind the build has no table for degrades to an empty query,
                // and the inventory makes any branch-sensitive under-derivation
                // visible.
                stubs.borrow_mut().insert(format!("worldQuery:{component}"));
                Ok(JsonValue::Array(Vec::new()))
            }
            other => Err(format!(
                "invalid argument: worldQuery: unknown component `{other}`; supported: {}",
                WORLD_QUERY_COMPONENTS
                    .iter()
                    .map(|component| format!("\"{component}\""))
                    .collect::<Vec<_>>()
                    .join(" | ")
            )),
        }
    }

    /// Whether `group` is `around` or stands inside it.
    fn holds(&self, around: u32, group: Option<u32>) -> bool {
        std::iter::successors(group, |&inner| self.groups[inner as usize].parent)
            .any(|group| group == around)
    }

    /// Answer `worldGroupQuery`. A name that finds nothing warns here, as the
    /// query is made: a script that then indexes the empty result throws, and
    /// `prl-build` passes this tool's error output on either way.
    pub(super) fn groups_named(&self, name: &str) -> JsonValue {
        let found: Vec<JsonValue> = self
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !name.is_empty() && group.name == name)
            .map(|(index, _)| json!({ "id": index }))
            .collect();
        if found.is_empty() && self.warned.borrow_mut().insert(name.to_owned()) {
            eprintln!("{}", self.nothing_named(name));
        }
        JsonValue::Array(found)
    }

    fn nothing_named(&self, name: &str) -> String {
        if self.unreached_groups.contains(name) {
            format!(
                "getMapGroups(\"{name}\") finds nothing: a map group has the name, but holds nothing a level script can reach. Brushes, waypoints, props, enemies, player starts, bake-only lights and lights buried in solid are out of a script's reach"
            )
        } else {
            let hint = match name.trim() {
                "Unnamed" => "; `Unnamed` is what the editor calls a group with no name",
                prefab if prefab.starts_with("prefab:") => {
                    "; a placed prefab goes by the prefab's own name, without `prefab:` and the version"
                }
                _ => "",
            };
            format!("getMapGroups(\"{name}\") finds nothing: no map group has the name{hint}")
        }
    }
}

const WORLD_QUERY_COMPONENTS: &[&str] = &[
    "light",
    "transform",
    "emitter",
    "fog_volume",
    "emissive_volume",
    "kinematic_mover",
    "trigger_volume",
    "teleporter",
    "ghost_link",
    "spawner",
    "projectile_trap",
    "attack_pool",
    "seam",
    "item_spawn",
    "particle",
    "sprite_visual",
];

/// The runtime identity snapshot shape: `id`, `position`, `tags`, and
/// `spawnedTags` on a spawner only.
fn member_snapshot_json(id: u32, member: &MapMember) -> JsonValue {
    let mut snapshot = JsonMap::new();
    snapshot.insert("id".to_owned(), JsonValue::from(id));
    snapshot.insert("position".to_owned(), vec3_json(member.position));
    snapshot.insert("tags".to_owned(), json!(member.tags));
    if member.kind == MapMemberKind::Spawner {
        snapshot.insert("spawnedTags".to_owned(), json!(member.spawned_tags));
    }
    JsonValue::Object(snapshot)
}

fn light_handle_json(light: &LightTableLight) -> JsonValue {
    json!({
        "id": light.index,
        "position": vec3_json(light.position),
        "tags": &light.tags,
        "isDynamic": light.is_dynamic,
        "component": component_json(&light.component),
    })
}

fn component_json(component: &LightComponentSnapshot) -> JsonValue {
    json!({
        "origin": vec3_json(component.origin),
        "lightType": &component.light_type,
        "intensity": component.intensity,
        "color": vec3_json(component.color),
        "falloffModel": &component.falloff_model,
        "falloffRange": component.falloff_range,
        "coneAngleInner": component.cone_angle_inner,
        "coneAngleOuter": component.cone_angle_outer,
        "coneDirection": component.cone_direction.map(vec3_json),
        "isDynamic": component.is_dynamic,
        "animation": component.animation.as_ref().map(animation_json),
    })
}

fn animation_json(animation: &LightAnimationSnapshot) -> JsonValue {
    json!({
        "periodMs": animation.period_ms,
        "phase": animation.phase,
        "playCount": animation.play_count,
        "startActive": animation.start_active,
        "brightness": &animation.brightness,
        "color": animation.color.as_ref().map(|values| values.iter().copied().map(vec3_json).collect::<Vec<_>>()),
        "direction": animation.direction.as_ref().map(|values| values.iter().copied().map(vec3_json).collect::<Vec<_>>()),
    })
}

fn vec3_json(value: [f32; 3]) -> JsonValue {
    json!({ "x": value[0], "y": value[1], "z": value[2] })
}

#[cfg(test)]
mod tests;
