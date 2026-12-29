// The dev mod's input block: controls-panel labels and order, Shift as tap-to-
// dash and hold-to-sprint on one key (left stick press on the pad), and glyph
// art per device family.
// See: docs/scripting-reference.md (Input commands and the `input` block)

import type { ModInput } from "postretro";
import { configureCommand } from "postretro";

export const devInput: ModInput = {
  commands: [
    configureCommand("move_forward", { label: "Forward", category: "MOVEMENT", order: 10 }),
    configureCommand("move_back", { label: "Back", category: "MOVEMENT", order: 11 }),
    configureCommand("move_left", { label: "Strafe left", category: "MOVEMENT", order: 12 }),
    configureCommand("move_right", { label: "Strafe right", category: "MOVEMENT", order: 13 }),
    configureCommand("look_x", { label: "Look left / right", category: "MOVEMENT", order: 14 }),
    configureCommand("look_y", { label: "Look up / down", category: "MOVEMENT", order: 15 }),
    configureCommand("jump", { label: "Jump", category: "MOVEMENT", order: 20 }),
    configureCommand("crouch", { label: "Crouch", category: "MOVEMENT", order: 21 }),
    configureCommand("sprint", {
      label: "Sprint",
      category: "MOVEMENT",
      order: 30,
      keyboardMouse: [{ input: "ShiftLeft", activator: "hold" }],
      gamepad: [{ input: "left_stick_press", activator: "hold" }],
    }),
    configureCommand("dash", {
      label: "Dash",
      category: "MOVEMENT",
      order: 31,
      keyboardMouse: [{ input: "ShiftLeft", activator: "tap", threshold: 0.2 }],
      gamepad: [{ input: "left_stick_press", activator: "tap", threshold: 0.2 }],
    }),
    configureCommand("shoot", { label: "Fire", category: "COMBAT", order: 40 }),
    configureCommand("alt_fire", { label: "Alt fire", category: "COMBAT", order: 41 }),
    configureCommand("quick_melee", {
      label: "Melee",
      category: "COMBAT",
      order: 46,
      keyboardMouse: [{ input: "KeyV" }],
      gamepad: [{ input: "right_shoulder" }],
    }),
    configureCommand("reload", { label: "Reload", category: "COMBAT", order: 42 }),
    configureCommand("use", { label: "Use", category: "COMBAT", order: 43 }),
    configureCommand("drop", { label: "Drop weapon", category: "COMBAT", order: 44 }),
    // Label and category only: `assist` inherits the engine default (hold on E /
    // gamepad west), bound while this mod declares an `assistable` state.
    configureCommand("assist", { label: "Revive teammate", category: "COMBAT", order: 45 }),
    configureCommand("cycle_wieldable_next", { label: "Next weapon", category: "WEAPONS", order: 50 }),
    configureCommand("cycle_wieldable_previous", {
      label: "Previous weapon",
      category: "WEAPONS",
      order: 51,
    }),
    configureCommand("toggle_last_wieldable", { label: "Last weapon", category: "WEAPONS", order: 52 }),
    // The engine puts the next mode on the right shoulder, which melee takes here.
    configureCommand("cycle_attack_mode_next", { gamepad: [] }),
    configureCommand("nav_confirm", { label: "Select", category: "MENUS", order: 60 }),
    configureCommand("nav_cancel", { label: "Back", category: "MENUS", order: 61 }),
    configureCommand("nav_menu", { label: "Pause", category: "MENUS", order: 62 }),
  ],
  glyphs: {
    keyboardMouse: "ui/glyphs/kbm",
    xbox: "ui/glyphs/xbox",
    playstation: "ui/glyphs/ps",
    nintendo: "ui/glyphs/nx",
  },
};
