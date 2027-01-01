//! The VM a held level's script will run in, built a little a frame while the
//! level waits beside the running one. The swap's `data_script` stage then only
//! loads and runs the script.
//! See: context/lib/boot_sequence.md §3 (The level script's VM) · context/lib/scripting.md §2

use std::time::Duration;

use postretro_scripting_core::runtime::LevelScriptVm;

use super::lifecycle_commit_watch::CommitWatch;
use super::*;
use crate::startup::level_loads::{ActiveLevelLoad, ActivePhase};

/// The CPU time of a frame past which it starts no more of a VM: it overruns by
/// one unit at most.
pub(super) const SCRIPT_VM_CPU_CAP: Duration = Duration::from_micros(750);
// With none, no frame would build any, and no swap would start.
const _: () = assert!(!SCRIPT_VM_CPU_CAP.is_zero());

impl ActiveLevelLoad {
    /// Its level is held, and has no script or a whole VM to run it in.
    pub(crate) fn script_vm_is_built(&self) -> bool {
        let ActivePhase::Ready(held) = &self.phase else {
            return false;
        };
        let vm = self.script_vm.as_ref();
        held.bundle.world.data_script.is_none() || vm.is_some_and(LevelScriptVm::is_built)
    }
}

impl App {
    /// Build a frame's share of the held level's VM. Once a Running frame, and
    /// nothing on one that does a swap's work.
    pub(super) fn build_held_script_vm(&mut self) {
        let lacks_a_vm = |load: &ActiveLevelLoad| load.is_beside() && !load.script_vm_is_built();
        if self.level_loads.frame_swaps || !self.level_loads.active().is_some_and(lacks_a_vm) {
            return;
        }
        let mut watch = self.new_script_vm_watch();
        let (Some(session), Some(load)) = (self.session.as_ref(), self.level_loads.active_mut())
        else {
            return;
        };
        let ActivePhase::Ready(held) = &load.phase else {
            return;
        };
        let Some(script) = &held.bundle.world.data_script else {
            return;
        };
        let vm = load
            .script_vm
            .get_or_insert_with(|| LevelScriptVm::for_script(script, &load.content_root));
        while !vm.is_built() && watch.spent() < SCRIPT_VM_CPU_CAP {
            session.scripting.script_runtime.build_level_vm_unit(vm);
            watch.end_work("script_vm");
        }
    }

    /// The held level's script, if it has one, has its VM ready.
    pub(crate) fn held_script_vm_is_built(&self) -> bool {
        let load = self.level_loads.active();
        load.is_some_and(ActiveLevelLoad::script_vm_is_built)
    }

    fn new_script_vm_watch(&mut self) -> CommitWatch {
        #[cfg(test)]
        if let Some(clock) = self.level_loads.test.script_vm_clock.take() {
            return CommitWatch::new(clock);
        }
        CommitWatch::by_real_time()
    }
}
