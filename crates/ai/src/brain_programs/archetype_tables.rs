// What NPCs of one archetype and graph resolve alike from the live descriptors:
// weapon attacks, strikes, draws, weapon names, tactical line and awareness. A
// level's crowd binds on one tick, so each archetype resolves once.
// See: context/lib/entity_model.md §7c

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::brain::ResolvedDraws;
use postretro_foundation::AwarenessDescriptor;
use postretro_foundation::attack_budget::AttackBudgetVocabulary;

use super::equipment::WeaponNames;
use super::graph_programs::GraphPrograms;
use super::projectile_attacks::{ResolvedProjectileAttack, resolve_projectile_attacks};
use super::strike_attacks::{Stance, StrikeAttacks, resolve_strike_attacks};
use super::tactical_range_m;
use crate::attack_turns::resolve_graph_draws;

/// What a resolution reads besides the archetype.
#[derive(Clone, Copy)]
pub(crate) struct LiveContent<'a> {
    pub(crate) descriptors: &'a [EntityTypeDescriptor],
    pub(crate) descriptor_generation: u64,
    pub(crate) attack_budgets: &'a AttackBudgetVocabulary,
}

/// Which NPCs share tables: those of one archetype whose bodies are alike.
#[derive(Clone, Copy, Default)]
pub(super) struct ArchetypeKey<'a> {
    /// The canonical name the NPCs were materialized from, if any.
    pub(super) name: Option<&'a str>,
    /// A strike's distances are measured from the body.
    pub(super) stance: Stance,
}

/// One archetype's tables over one graph's programs. Nothing here changes once
/// resolved.
#[derive(Clone)]
pub(crate) struct ArchetypeTables {
    pub(super) programs: Arc<GraphPrograms>,
    /// The canonical name the NPCs were materialized from, if any.
    archetype: Option<String>,
    stance: Stance,
    pub(super) resolved_projectile_attacks: HashMap<String, ResolvedProjectileAttack>,
    pub(super) strike_attacks: StrikeAttacks,
    /// Each attack's resolved draws, in the graph's attack-name order.
    pub(super) attack_draws: Vec<ResolvedDraws>,
    pub(super) weapon_names: Arc<WeaponNames>,
    /// The tactical line in metres.
    pub(super) tactical_range_m: f32,
    pub(super) awareness: AwarenessDescriptor,
}

impl ArchetypeTables {
    /// `live` is the archetype's live descriptor, `None` once a reload dropped
    /// it: what it no longer declares comes from the graph.
    pub(super) fn resolve(
        programs: Arc<GraphPrograms>,
        key: ArchetypeKey<'_>,
        live: Option<&EntityTypeDescriptor>,
        content: LiveContent<'_>,
        warned: &mut HashSet<String>,
    ) -> Self {
        let graph = programs.graph();
        let behavior = live.and_then(|live| live.behavior.as_deref());
        let LiveContent {
            descriptors,
            descriptor_generation,
            attack_budgets,
        } = content;
        Self {
            resolved_projectile_attacks: resolve_projectile_attacks(
                graph,
                behavior,
                descriptors,
                warned,
            ),
            strike_attacks: resolve_strike_attacks(
                key,
                graph,
                behavior,
                descriptors,
                descriptor_generation,
                warned,
            ),
            attack_draws: resolve_graph_draws(graph, behavior, attack_budgets, warned),
            weapon_names: Arc::new(WeaponNames::resolve(graph, descriptors, live)),
            tactical_range_m: tactical_range_m(
                key.name,
                behavior.unwrap_or(graph),
                descriptor_generation,
                warned,
            ),
            awareness: behavior.unwrap_or(graph).awareness(),
            archetype: key.name.map(str::to_string),
            stance: key.stance,
            programs,
        }
    }
}

/// The tables of every archetype a bound NPC holds, resolved against one
/// content. A level has few, so a list finds one without building a key.
#[derive(Default)]
pub(super) struct ArchetypeTableList {
    descriptor_generation: Option<u64>,
    resolved: Vec<Arc<ArchetypeTables>>,
}

impl ArchetypeTableList {
    /// Forget what an earlier content resolved.
    pub(super) fn follow(&mut self, descriptor_generation: u64, budgets_changed: bool) {
        if budgets_changed || self.descriptor_generation != Some(descriptor_generation) {
            self.resolved.clear();
            self.descriptor_generation = Some(descriptor_generation);
        }
    }

    /// The tables of `key` over `programs`, resolved on the first call.
    pub(super) fn get_or_resolve(
        &mut self,
        programs: &Arc<GraphPrograms>,
        key: ArchetypeKey<'_>,
        live: Option<&EntityTypeDescriptor>,
        content: LiveContent<'_>,
        warned: &mut HashSet<String>,
    ) -> Arc<ArchetypeTables> {
        let found = self.resolved.iter().find(|tables| {
            Arc::ptr_eq(&tables.programs, programs)
                && tables.archetype.as_deref() == key.name
                && tables.stance == key.stance
        });
        if let Some(tables) = found {
            return Arc::clone(tables);
        }
        let programs = Arc::clone(programs);
        let tables = Arc::new(ArchetypeTables::resolve(
            programs, key, live, content, warned,
        ));
        self.resolved.push(Arc::clone(&tables));
        tables
    }

    /// Drop the tables no NPC holds any more, and with them their hold on the
    /// graph's programs.
    pub(super) fn drop_unheld(&mut self) {
        self.resolved.retain(|tables| Arc::strong_count(tables) > 1);
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.resolved.len()
    }
}
