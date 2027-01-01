//! Quake `level_seam` authoring: regions, keys, landmarks resolved to
//! destinations; and `level_seam_prefetch`, resolved to the seam it names.
//! See: context/lib/build_pipeline.md §Custom FGD, §PRL section IDs (Seams, id 61)
use super::destinations::{Destinations, Referrer};
use super::player_starts::has_player_spawn;
use super::teleporters::{enabled_on_spawn, optional, region_brushes, region_companion, required};
use crate::map_data::{MapEntityRecord, MapSeamPrefetchRegion};
use crate::name_scope::{GroupId, GroupTree};
use anyhow::{Result, bail};
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_format::seams::{
    MAX_SEAMS, SEAM_CLASSNAME, SEAM_SOURCE_ENTITY_KEY, SeamActivation, SeamMode, SeamReactionNames,
    SeamRecord, SeamsSection,
};
use shambler::{GeoMap, brush::BrushId};
use std::collections::HashMap;

/// The brush entity that authors a seam's prefetch region. The compiler reads
/// it and writes no entity for it.
pub(super) const SEAM_PREFETCH_CLASSNAME: &str = "level_seam_prefetch";

/// The reactions a classic seam never runs: it has no wait to tell of.
const SEAMLESS_ONLY_KEYS: [&str; 3] = ["on_waiting", "on_ready", "on_cancelled"];

/// A seam read from its entity, its landmark not yet resolved.
struct Pending {
    record: SeamRecord,
    group: Option<GroupId>,
    /// The authored `teleport_destination` name; `None` keeps the bounds
    /// centre at yaw 0 the record already holds.
    landmark: Option<String>,
}

/// A prefetch region read from its entity, its seam not yet resolved.
struct PendingPrefetch {
    entity_index: usize,
    seam: String,
    brushes: Vec<EnvironmentBrush>,
}

#[derive(Default)]
pub(super) struct SeamParser {
    pending: Vec<Pending>,
    prefetch: Vec<PendingPrefetch>,
}

impl SeamParser {
    /// Read one `level_seam` entity. An authored landmark resolves at
    /// [`Self::finish`], so its destination may follow the seam in map order.
    // The argument list mirrors `TeleporterParser::extract`, which the region
    // parsers share, hence the allow.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn extract(
        &mut self,
        geo: &GeoMap,
        ids: &[BrushId],
        props: &HashMap<String, String>,
        scale: f64,
        index: usize,
        group: Option<GroupId>,
        companions: &mut Vec<MapEntityRecord>,
    ) -> Result<()> {
        let entity = entity_label(index, SEAM_CLASSNAME);
        if self.pending.len() >= MAX_SEAMS {
            bail!("{entity} exceeds the {MAX_SEAMS} seam limit");
        }
        let source_entity =
            u32::try_from(index).map_err(|_| anyhow::anyhow!("{entity} index exceeds u32"))?;
        let name = required(props, "name", &entity)?.to_owned();
        if self.pending.iter().any(|seam| seam.record.name == name) {
            bail!("{entity} duplicate seam name `{name}`");
        }
        // A catalog id: the compiler sees one map, so the catalog checks it
        // at activation.
        let target = required(props, "target", &entity)?.to_owned();
        let activation = match optional(props, "activation").unwrap_or("touch") {
            "touch" => SeamActivation::Touch,
            "use" => SeamActivation::Use,
            other => bail!("{entity} unknown activation `{other}`"),
        };
        let mode = match optional(props, "mode").unwrap_or("classic") {
            "classic" => SeamMode::Classic,
            "seamless" => SeamMode::Seamless,
            other => bail!("{entity} unknown mode `{other}`"),
        };
        if mode == SeamMode::Classic {
            let unused: Vec<String> = SEAMLESS_ONLY_KEYS
                .into_iter()
                .filter(|key| optional(props, key).is_some())
                .map(|key| format!("`{key}`"))
                .collect();
            if !unused.is_empty() {
                log::warn!(
                    "[Compiler] {entity} never runs its {}: seam `{name}` is classic, and only a \
                     seamless seam has these events",
                    unused.join(", "),
                );
            }
        }
        let enabled_on_spawn = enabled_on_spawn(props, &entity)?;
        let landmark = optional(props, "landmark").map(str::to_owned);
        let brushes = region_brushes(geo, ids, scale, SEAM_CLASSNAME, &entity)?;
        let companion = region_companion(
            props,
            SEAM_CLASSNAME,
            &brushes,
            SEAM_SOURCE_ENTITY_KEY,
            source_entity,
        );
        // The companion stands at the brushes' union AABB centre: the
        // defaulted landmark, at yaw 0.
        let centre = companion.origin.as_vec3().to_array();
        if centre.iter().any(|v| !v.is_finite()) {
            bail!("{entity} bounds centre exceeds engine precision");
        }
        companions.push(companion);
        let reaction = |key| optional(props, key).unwrap_or_default().to_owned();
        self.pending.push(Pending {
            record: SeamRecord {
                source_entity,
                name,
                target,
                activation,
                mode,
                enabled_on_spawn,
                brushes,
                landmark_origin: centre,
                landmark_yaw: 0.0,
                reactions: SeamReactionNames {
                    on_arrive: reaction("on_arrive"),
                    on_waiting: reaction("on_waiting"),
                    on_ready: reaction("on_ready"),
                    on_cancelled: reaction("on_cancelled"),
                },
            },
            group,
            landmark,
        });
        Ok(())
    }

    /// Read one `level_seam_prefetch` entity. Its seam resolves at
    /// [`Self::finish`], so the two may stand in either map order.
    pub(super) fn extract_prefetch(
        &mut self,
        geo: &GeoMap,
        ids: &[BrushId],
        props: &HashMap<String, String>,
        scale: f64,
        index: usize,
    ) -> Result<()> {
        let entity = entity_label(index, SEAM_PREFETCH_CLASSNAME);
        self.prefetch.push(PendingPrefetch {
            entity_index: index,
            seam: required(props, "seam", &entity)?.to_owned(),
            brushes: region_brushes(geo, ids, scale, SEAM_PREFETCH_CLASSNAME, &entity)?,
        });
        Ok(())
    }

    /// Warn once when the map holds a seam but no player start: a blocked
    /// arrival, or a crossing into a map without the seam, falls back to one.
    pub(super) fn warn_without_player_spawn(&self, map_entities: &[MapEntityRecord]) {
        let Some(first) = self.pending.first() else {
            return;
        };
        if has_player_spawn(map_entities) {
            return;
        }
        log::warn!(
            "[Compiler] {} `{}`: map has a level_seam but no player_spawn; an arrival \
             that is blocked or finds no matching seam has no player start to fall back to",
            entity_label(first.record.source_entity as usize, SEAM_CLASSNAME),
            first.record.name,
        );
    }

    /// Resolve every authored landmark against the map's teleport
    /// destinations, the same table teleporters and ghost links resolve against,
    /// and every prefetch region against the seams.
    pub(super) fn finish(
        self,
        destinations: &Destinations,
        groups: &GroupTree,
    ) -> Result<(SeamsSection, Vec<MapSeamPrefetchRegion>)> {
        let mut seams = Vec::with_capacity(self.pending.len());
        for pending in self.pending {
            let mut record = pending.record;
            if let Some(landmark) = pending.landmark {
                let entity = entity_label(record.source_entity as usize, SEAM_CLASSNAME);
                let from = Referrer {
                    entity: &entity,
                    group: pending.group,
                };
                let destination = destinations.landmark(groups, from, &landmark)?;
                record.landmark_origin = destination.origin;
                record.landmark_yaw = destination.yaw;
            }
            seams.push(record);
        }
        let regions = resolve_prefetch(self.prefetch, &seams)?;
        Ok((SeamsSection { seams }, regions))
    }
}

/// Each region with its seam's index. Two regions for one seam fail whatever
/// its mode, so switching a seam to `seamless` never reveals a build error.
fn resolve_prefetch(
    prefetch: Vec<PendingPrefetch>,
    seams: &[SeamRecord],
) -> Result<Vec<MapSeamPrefetchRegion>> {
    let mut region_of_seam: HashMap<usize, usize> = HashMap::new();
    let mut regions = Vec::with_capacity(prefetch.len());
    for region in prefetch {
        let entity = entity_label(region.entity_index, SEAM_PREFETCH_CLASSNAME);
        let name = region.seam;
        let Some(seam) = seams.iter().position(|seam| seam.name == name) else {
            bail!("{entity} names unknown seam `{name}`");
        };
        if let Some(earlier) = region_of_seam.insert(seam, region.entity_index) {
            bail!(
                "{entity} names seam `{name}`, whose prefetch region is already entity {earlier}; \
                 one entity may hold several brushes"
            );
        }
        if seams[seam].mode == SeamMode::Classic {
            log::warn!(
                "[Compiler] {entity} is ignored: seam `{name}` is classic and prefetches nothing"
            );
            continue;
        }
        regions.push(MapSeamPrefetchRegion {
            seam_index: u32::try_from(seam)?,
            brushes: region.brushes,
        });
    }
    Ok(regions)
}

fn entity_label(index: usize, classname: &str) -> String {
    format!("entity {index} '{classname}'")
}

#[cfg(test)]
#[path = "seams/prefetch_tests.rs"]
mod prefetch_tests;
#[cfg(test)]
#[path = "seams/tests.rs"]
mod tests;
