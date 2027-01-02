// The wire names of every system reaction, for consumers below `entities`.
// See: context/lib/scripting.md §10.4

/// Every system reaction primitive. `entities`' `SystemReactionKind::ALL` is
/// the source of truth; its drift test keeps this list equal to it. The
/// script compiler's light pass reads it to admit a system sequence step.
pub const SYSTEM_REACTION_PRIMITIVES: [&str; 35] = [
    "playSound",
    "rumble",
    "flashScreen",
    "vignette",
    "screenShake",
    "spawnParticles",
    "showDialog",
    "openMenu",
    "closeDialog",
    "loadLevel",
    "restartLevel",
    "returnToFrontend",
    "leaveSession",
    "endSession",
    "hostSession",
    "joinSession",
    "continueRun",
    "newRun",
    "deleteRun",
    "selectCharacter",
    "createCharacter",
    "deleteCharacter",
    "checkpoint",
    "saveRun",
    "setState",
    "setSentiment",
    "adjustSentiment",
    "setFriendlyFire",
    super::ghost_audio::SET_GHOST_AUDIO,
    super::sky_control::SET_SKY_CONTROL,
    super::sky_control::PLAY_SKY_CONTROL,
    "cellWrite",
    "appendText",
    "backspaceText",
    "clearText",
];
