import type { CommandId, ModInput, ModInputCommand, ModManifest } from "postretro";
import { configureCommand, defineMod } from "postretro";

// The `input` block example from docs/scripting-reference.md ("Input commands and the `input` block").
const altFireHidden = configureCommand("alt_fire", { show: false });
const dash = configureCommand("dash", {
  label: "Dash", category: "MOVEMENT", order: 31,
  keyboardMouse: [{ input: "ShiftLeft", activator: "tap", threshold: 0.2 }],
  gamepad: [{ input: "left_stick_press", activator: "tap", threshold: 0.2 }],
});
const jump = configureCommand("jump", { label: "Jump", category: "MOVEMENT", order: 20 });
const manifest: ModManifest = defineMod({
  name: "Neon",
  id: "acme.neon",
  version: "1",
  input: {
    commands: [jump, dash, altFireHidden],
    glyphs: { keyboardMouse: "ui/glyphs/kbm", xbox: "ui/glyphs/xbox",
              playstation: "ui/glyphs/ps", nintendo: "ui/glyphs/nx" },
  },
});

// Settings are optional, and an entry written directly, without the builder,
// is the same type.
const bare = configureCommand("crouch");
const raw: ModInputCommand = { command: "sprint", gamepad: [] };
const withRaw: ModInput = { commands: [raw, bare, { command: "use", label: "Use" }] };

const uiCommand: CommandId = "nav_confirm";
// @ts-expect-error Mod-defined commands are reserved; the command set is engine-closed.
const modCommand: CommandId = "postretro.dev.dash";
// @ts-expect-error A mod-defined command cannot be configured.
const modConfigured = configureCommand("postretro.dev.dash", { label: "Dash" });
// @ts-expect-error A misspelled command ID is not a `CommandId`.
const misspelled = configureCommand("dahs", { label: "Dash" });

const unknownRaw: ModInput = {
  // @ts-expect-error A raw entry's `command` is a `CommandId` too.
  commands: [{ command: "dahs", label: "Dash" }],
};

const retiredMap: ModInput = {
  // @ts-expect-error The map keyed by command ID is retired: `commands` is a list.
  commands: { dash: { label: "Dash" } },
};

// @ts-expect-error The first argument names the command; settings cannot carry another.
const commandInSettings = configureCommand("use", { command: "jump", label: "Use" });

const unknownActivator = configureCommand("dash", {
  // @ts-expect-error The activator set is closed: press, release, tap, hold.
  keyboardMouse: [{ input: "ShiftLeft", activator: "doubleTap" }],
});

void [
  manifest,
  withRaw,
  uiCommand,
  modCommand,
  modConfigured,
  misspelled,
  unknownRaw,
  retiredMap,
  commandInSettings,
  unknownActivator,
];
