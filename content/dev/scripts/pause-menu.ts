import {
  Text,
  Tree,
  VStack,
  defineTheme,
  defineUiTree,
  getDesignTokens,
} from "postretro/ui";
import { action, askExit, askQuit, backAction, footer, openOptions } from "./frontend-menu";

const pauseTheme = defineTheme({
  color: {
    ok: [0.12, 0.72, 0.40, 1.0],
    panel: {
      default: [0.018, 0.026, 0.039, 0.92],
    },
  },
  font: {
    primary: "Space Grotesk",
    mono: "Space Grotesk",
  },
  fontWeight: {
    strong: 700,
  },
  spacing: {
    m: 8,
    l: 16,
  },
});

const { color, font, fontWeight, spacing } = getDesignTokens(pauseTheme);

export const pauseMenu = defineUiTree({
  name: "pauseMenu",
  tree: Tree(
    {
      anchor: "center",
      offset: [0.0, 0.0],
      captureMode: "capture",
      initialFocus: "pauseResume",
      accessibleName: "Pause menu",
      role: "group",
    },
    VStack(
      {
        gap: spacing.m,
        padding: spacing.l,
        align: "stretch",
        focus: { policy: "linear", wrap: true },
        fill: color.panel.default,
      },
      [
        Text({
          content: "Paused",
          fontSize: 24,
          font: font.mono,
          fontWeight: fontWeight.strong,
          color: color.ok,
        }),
        // The frontend's grammar: boxed controls, and the footer's way back,
        // which here resumes play.
        action("secondary", {
          id: "pauseOptions",
          label: "Options",
          onPress: openOptions,
        }),
        action("secondary", {
          id: "pauseQuitToMenu",
          label: "Quit to menu",
          onPress: askQuit,
        }),
        action("secondary", {
          id: "pauseExitDesktop",
          label: "Exit to desktop",
          onPress: askExit,
        }),
        footer(backAction("pauseResume", "Resume")),
      ],
    ),
  ),
});
