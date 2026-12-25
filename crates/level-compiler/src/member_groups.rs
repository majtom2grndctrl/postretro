// The map group around each record a level script or a scoped tag can reach.
// See: context/lib/build_pipeline.md §Map groups

use postretro_level_format::assemblies::AssemblyTable;

use crate::name_scope::{GroupId, GroupTree};

/// The map's groups, and the innermost one around each record of the tables a
/// script can reach. Positions count in the parsed map's own lists.
#[derive(Debug, Clone, Default)]
pub struct MemberGroups {
    pub tree: GroupTree,
    by_table: [Vec<Option<GroupId>>; AssemblyTable::COUNT],
}

impl MemberGroups {
    pub fn new(tree: GroupTree) -> Self {
        Self {
            tree,
            by_table: Default::default(),
        }
    }

    /// Say that every record a table gained since the last call is in `group`.
    /// The parser calls it once per entity it has read, whichever lists that
    /// entity landed in.
    pub fn record_new(
        &mut self,
        lengths: [(AssemblyTable, usize); AssemblyTable::COUNT],
        group: Option<GroupId>,
    ) {
        for (table, length) in lengths {
            self.by_table[table as usize].resize(length, group);
        }
    }

    /// One entry per record of `table`.
    pub fn of_table(&self, table: AssemblyTable) -> &[Option<GroupId>] {
        &self.by_table[table as usize]
    }
}
