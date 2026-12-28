// What binding a behavior graph derives from the graph alone: its guards, row
// leads and candidate filter, bound once and shared by every NPC holding it.
// See: context/lib/entity_model.md §7c

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use postretro_foundation::{
    BakedIr, BehaviorActivityDescriptor, BehaviorGraphDescriptor, BehaviorGraphEnvelope,
    BehaviorLayerDescriptor, BehaviorSelectorEntry, BoundProgram, CURRENT_IR_VERSION, GuardedRow,
    IrType, bind,
};

use super::attack_rows::{RowLead, row_leads};
use crate::brain_scope::BrainScope;
use crate::candidate_scope::CandidateScope;

/// Guards for one descriptor envelope. `wildcard` and every activity's `rows`
/// remain in their authored declaration order. `None` is a disabled edge. Each
/// list's `leads` say, row for row, what a flinch holds.
pub(crate) struct BoundEnvelope {
    pub(crate) wildcard: Vec<Option<BoundProgram<BrainScope>>>,
    pub(crate) wildcard_leads: Vec<RowLead>,
    pub(crate) activities: Vec<BoundActivity>,
}

pub(crate) struct BoundActivity {
    pub(crate) rows: Vec<Option<BoundProgram<BrainScope>>>,
    pub(crate) leads: Vec<RowLead>,
    /// Parallel to the descriptor activity's `layers` BTreeMap. Selector guards
    /// bind here for the AI-owned `move`/`offense` names; other selectors keep
    /// `None` slots for alignment. A nested graph stores its flattened
    /// child-envelope index.
    pub(crate) layers: Vec<BoundLayer>,
}

pub(crate) enum BoundLayer {
    Selector(Vec<Option<BoundProgram<BrainScope>>>),
    Graph(usize),
}

/// One graph's bound programs. Nothing here changes after binding, and nothing
/// here comes from an entity: an NPC's own state stays on its brain and in its
/// `BrainEntityPrograms`.
pub(crate) struct GraphPrograms {
    graph: Arc<BehaviorGraphDescriptor>,
    envelopes: Vec<BoundEnvelope>,
    candidate_filter: Option<BoundProgram<CandidateScope>>,
}

impl GraphPrograms {
    pub(crate) fn bind(
        scope: &BrainScope,
        candidate_scope: &CandidateScope,
        graph: Arc<BehaviorGraphDescriptor>,
        warned: &mut HashSet<String>,
    ) -> Self {
        let mut envelopes = Vec::new();
        bind_envelope(
            scope,
            &graph,
            &graph.envelope,
            &mut Vec::new(),
            &mut envelopes,
            warned,
        );
        let candidate_filter = graph
            .candidate_filter
            .as_ref()
            .and_then(|filter| bind_candidate_filter(scope, candidate_scope, filter, warned));
        Self {
            graph,
            envelopes,
            candidate_filter,
        }
    }

    pub(super) fn graph(&self) -> &Arc<BehaviorGraphDescriptor> {
        &self.graph
    }

    pub(super) fn envelope(&self, index: usize) -> Option<&BoundEnvelope> {
        self.envelopes.get(index)
    }

    pub(super) fn candidate_filter(&self) -> Option<&BoundProgram<CandidateScope>> {
        self.candidate_filter.as_ref()
    }
}

/// The programs of every graph a bound NPC holds, keyed by the graph's
/// address. An entry holds its graph, so no other graph can take an address
/// that is still a key.
#[derive(Default)]
pub(super) struct GraphProgramTable {
    bound: HashMap<usize, Arc<GraphPrograms>>,
}

impl GraphProgramTable {
    /// `graph`'s programs, bound on the first call for that allocation.
    pub(super) fn get_or_bind(
        &mut self,
        scope: &BrainScope,
        candidate_scope: &CandidateScope,
        graph: &Arc<BehaviorGraphDescriptor>,
        warned: &mut HashSet<String>,
    ) -> Arc<GraphPrograms> {
        let programs = self
            .bound
            .entry(Arc::as_ptr(graph) as usize)
            .or_insert_with(|| {
                Arc::new(GraphPrograms::bind(
                    scope,
                    candidate_scope,
                    Arc::clone(graph),
                    warned,
                ))
            });
        Arc::clone(programs)
    }

    /// Drop the programs of each graph no NPC's entry holds any more.
    pub(super) fn drop_unheld(&mut self) {
        self.bound
            .retain(|_, programs| Arc::strong_count(programs) > 1);
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.bound.len()
    }
}

/// Bind `envelope` and everything nested in it. `enclosing` is every activity
/// around it, root first.
fn bind_envelope<'g>(
    scope: &BrainScope,
    graph: &BehaviorGraphDescriptor,
    envelope: &'g BehaviorGraphEnvelope,
    enclosing: &mut Vec<&'g BehaviorActivityDescriptor>,
    envelopes: &mut Vec<BoundEnvelope>,
    warned: &mut HashSet<String>,
) -> usize {
    let index = envelopes.len();
    let wildcard = envelope
        .transitions
        .get("*")
        .map(Vec::as_slice)
        .unwrap_or_default();
    envelopes.push(BoundEnvelope {
        wildcard: bind_rows(scope, wildcard, warned),
        wildcard_leads: row_leads(graph, enclosing, envelope, wildcard),
        activities: Vec::new(),
    });

    let mut activities = Vec::with_capacity(envelope.activities.len());
    for (name, activity) in &envelope.activities {
        let local = envelope
            .transitions
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let rows = bind_rows(scope, local, warned);
        let leads = row_leads(graph, enclosing, envelope, local);
        let mut layers = Vec::with_capacity(activity.layers.len());
        for (layer_name, layer) in &activity.layers {
            match layer {
                BehaviorLayerDescriptor::Selector(entries) => {
                    let programs = if matches!(layer_name.as_str(), "move" | "offense") {
                        entries
                            .iter()
                            .map(|entry| match entry {
                                BehaviorSelectorEntry::Row(row) => row
                                    .when
                                    .as_ref()
                                    .and_then(|when| bind_guard(scope, when, warned)),
                                BehaviorSelectorEntry::Motion(_) => None,
                            })
                            .collect()
                    } else {
                        let mut programs = Vec::with_capacity(entries.len());
                        programs.resize_with(entries.len(), || None);
                        programs
                    };
                    layers.push(BoundLayer::Selector(programs));
                }
                BehaviorLayerDescriptor::Graph(child) => {
                    enclosing.push(activity);
                    layers.push(BoundLayer::Graph(bind_envelope(
                        scope, graph, child, enclosing, envelopes, warned,
                    )));
                    enclosing.pop();
                }
            }
        }
        activities.push(BoundActivity {
            rows,
            leads,
            layers,
        });
    }
    envelopes[index].activities = activities;
    index
}

fn bind_rows(
    scope: &BrainScope,
    rows: &[GuardedRow],
    warned: &mut HashSet<String>,
) -> Vec<Option<BoundProgram<BrainScope>>> {
    rows.iter()
        .map(|row| bind_guard(scope, &row.when, warned))
        .collect()
}

fn bind_guard(
    scope: &BrainScope,
    node: &postretro_foundation::IrNode,
    warned: &mut HashSet<String>,
) -> Option<BoundProgram<BrainScope>> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: node.clone(),
    };
    match bind(&baked, scope) {
        Ok(program) if program.root_type == IrType::Bool => Some(program),
        Ok(program) => {
            let reason = format!("guard root is {:?}, not boolean", program.root_type);
            if warned.insert(format!("brain-guard:{reason}")) {
                log::warn!("[AI] behavior {reason}; the affected edge is disabled");
            }
            None
        }
        Err(error) => {
            let reason = error.to_string();
            if warned.insert(format!("brain-guard:{reason}")) {
                log::warn!(
                    "[AI] behavior guard could not be bound ({reason}); the affected edge is disabled"
                );
            }
            None
        }
    }
}

fn bind_candidate_filter(
    _brain_scope: &BrainScope,
    scope: &CandidateScope,
    filter: &postretro_foundation::IrNode,
    warned: &mut HashSet<String>,
) -> Option<BoundProgram<CandidateScope>> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: filter.clone(),
    };
    match bind(&baked, scope) {
        Ok(program) if program.root_type == IrType::Bool => Some(program),
        Ok(program) => {
            let reason = format!(
                "candidate filter root is {:?}, not boolean",
                program.root_type
            );
            if warned.insert(format!("candidate-filter:{reason}")) {
                log::warn!("[AI] behavior {reason}; candidate filtering is disabled");
            }
            None
        }
        Err(error) => {
            let reason = error.to_string();
            if warned.insert(format!("candidate-filter:{reason}")) {
                log::warn!("[AI] candidate filter could not be bound ({reason}); it is disabled");
            }
            None
        }
    }
}
