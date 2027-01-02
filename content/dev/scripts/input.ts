// The dev mod's input block: controls-panel labels and order, Shift as tap-to-
// dash and hold-to-sprint on one key (left stick press on the pad), and glyph
// art per device family.
// See: docs/scripting-reference.md (Input commands and the `input` block)

import type { ModInput } from "postretro";
import { configureCommand } from "postretro";

export const devInput: ModInput = {
  commands: [
    configureCommand("move_forward", { label: "Forward", category: "Movement", order: 10 }),
    configureCommand("move_back", { label: "Back", category: "Movement", order: 11 }),
    configureCommand("move_left", { label: "Strafe left", category: "Movement", order: 12 }),
    configureCommand("move_right", { label: "Strafe right", category: "Movement", order: 13 }),
    configureCommand("look_x", { label: "Look left / right", category: "Movement", order: 14 }),
    configureCommand("look_y", { label: "Look up / down", category: "Movement", order: 15 }),
    configureCommand("jump", { label: "Jump", category: "Movement", order: 20 }),
    configureCommand("crouch", { label: "Crouch", category: "Movement", order: 21 }),
    configureCommand("sprint", {
      label: "Sprint",
      category: "Movement",
      order: 30,
      keyboardMouse: [{ input: "ShiftLeft", activator: "hold" }],
      gamepad: [{ input: "left_stick_press", activator: "hold" }],
    }),
    configureCommand("dash", {
      label: "Dash",
      category: "Movement",
      order: 31,
      keyboardMouse: [{ input: "ShiftLeft", activator: "tap", threshold: 0.2 }],
      gamepad: [{ input: "left_stick_press", activator: "tap", threshold: 0.2 }],
    }),
    configureCommand("shoot", { label: "Fire", category: "Combat", order: 40 }),
    configureCommand("alt_fire", { label: "Alt fire", category: "Combat", order: 41 }),
    configureCommand("quick_melee", {
      label: "Melee",
      category: "Combat",
      order: 46,
      keyboardMouse: [{ input: "KeyV" }],
      gamepad: [{ input: "right_shoulder" }],
    }),
    configureCommand("reload", { label: "Reload", category: "Combat", order: 42 }),
    configureCommand("use", { label: "Use", category: "Combat", order: 43 }),
    configureCommand("drop", { label: "Drop weapon", category: "Combat", order: 44 }),
    // Label and category only: `assist` inherits the engine default (E or
    // gamepad west, beside `use`), bound while this mod declares an `assistable` state.
    configureCommand("assist", { label: "Revive teammate", category: "Combat", order: 45 }),
    // Hold the action key for a second to trade the weapon in hand for one on
    // the floor; a tap is `use`. Beside a downed teammate the hold revives.
    configureCommand("trade_wieldable", {
      label: "Trade weapon",
      category: "Combat",
      order: 47,
      keyboardMouse: [{ input: "KeyE", activator: "hold", threshold: 1 }],
      gamepad: [{ input: "west", activator: "hold", threshold: 1 }],
    }),
    configureCommand("cycle_wieldable_next", { label: "Next weapon", category: "Weapons", order: 50 }),
    configureCommand("cycle_wieldable_previous", {
      label: "Previous weapon",
      category: "Weapons",
      order: 51,
    }),
    configureCommand("toggle_last_wieldable", { label: "Last weapon", category: "Weapons", order: 52 }),
    // The engine puts the next mode on the right shoulder, which melee takes here.
    configureCommand("cycle_attack_mode_next", { gamepad: [] }),
    configureCommand("nav_confirm", { label: "Select", category: "Menus", order: 60 }),
    configureCommand("nav_cancel", { label: "Back", category: "Menus", order: 61 }),
    configureCommand("nav_menu", { label: "Pause", category: "Menus", order: 62 }),
  ],
  glyphs: {
    keyboardMouse: "ui/glyphs/kbm",
    xbox: "ui/glyphs/xbox",
    playstation: "ui/glyphs/ps",
    nintendo: "ui/glyphs/nx",
  },
};
