// The mod author's optional `ModManifest.saves` block, as both SDK drains
// produce it: how many character and run save slots the mod keeps, and what
// quitting does to a run.
// See: context/lib/scripting.md §5 (Durable State Store)

/// Engine cap on `saves.characterSlots`. Catalog rows are fixed-capacity, so
/// the cap sizes the engine slot table and the frontend's `forEach` unroll.
pub const MAX_CHARACTER_SLOTS: usize =
    postretro_entities::engine_state_collections::SAVES_CHARACTERS_LIST.capacity;
/// Engine cap on `saves.runSlots`, for the same reason as
/// [`MAX_CHARACTER_SLOTS`].
pub const MAX_RUN_SLOTS: usize =
    postretro_entities::engine_state_collections::SAVES_RUNS_LIST.capacity;

/// A mod's `saves` block. A mod without one carries the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SavesManifest {
    /// The slots the mod declares; `None` gives it one character and one run,
    /// created and selected for it, with that run always active.
    pub slots: Option<SaveSlotCounts>,
    pub on_quit: OnQuit,
}

/// How many slots of each kind: at least 1, and at most its cap. The resolver
/// clamps or defaults an authored value with a warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveSlotCounts {
    pub characters: usize,
    pub runs: usize,
}

/// What quitting to the menu or to the desktop, or joining another game, does
/// to the run in play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnQuit {
    /// It saves as it stands, beside the character.
    #[default]
    Keep,
    /// Neither saves: both are as the last save left them.
    Revert,
}

impl SavesManifest {
    pub const fn with_slots(characters: usize, runs: usize) -> Self {
        Self {
            slots: Some(SaveSlotCounts { characters, runs }),
            on_quit: OnQuit::Keep,
        }
    }
}
