// Text shadow fixture: a theme that declares shadows, and text that takes each
// form of `textShadow`: absent, a token, a shadow object and "none".
//
// A review and test fixture. The dev mod does not import it; the engine's tests
// run it as a mod of its own.

import { defineMod } from "postretro";
import {
  Button,
  Glyph,
  Slider,
  Text,
  Tree,
  VStack,
  definePresentationTemplate,
  defineTheme,
  defineUiTree,
  getDesignTokens,
} from "postretro/ui";

const theme = defineTheme({
  color: { panel: { default: [0.02, 0.03, 0.04, 0.92] } },
  textShadow: {
    default: { color: [0, 0, 0, 0.9], outline: 1, blur: 4, strength: 1.6 }, // the engine's values
    hud: {
      alert: { color: [0.2, 0, 0, 1], outline: 2, blur: 6, offset: [0, 2] }, // groups nest
    },
  },
});
const { color, textShadow } = getDesignTokens(theme);

export const textShadows = defineUiTree({
  name: "textShadows.fixture",
  tree: Tree(
    { anchor: "center", offset: [0, 0], captureMode: "capture", accessibleName: "Text shadows", role: "group" },
    VStack({ gap: 12, localState: { scope: "fixture", cells: { brightness: 0.5 } } }, [
      Text({ content: "OPEN SEATS 2" }), // bare: `default`
      VStack({ fill: color.panel.default }, [Text({ content: "AMMO" })]), // on a fill: none
      Text({ content: "LOW AMMO", textShadow: textShadow.hud.alert }), // a token, fill or not
      Text({ content: "NEW", textShadow: { color: [0, 0, 0, 1], outline: 1 } }), // outline only
      Text({ content: "watermark", textShadow: "none" }), // opt out
      Button({ id: "resume", label: "Resume", onPress: "ui.dismiss", textShadow: textShadow.hud.alert }),
      Slider({
        id: "brightness",
        label: "Brightness",
        bind: { local: "brightness" },
        min: 0,
        max: 1,
        step: 0.1,
        textShadow: "none",
      }),
      // A widget's own shadow may take its color from the theme.
      Glyph({ command: "nav_confirm", textShadow: { color: color.panel.default, blur: 8, strength: 2 } }),
    ]),
  ),
});

export const damageNumber = definePresentationTemplate({
  root: Text({ content: "42", textShadow: textShadow.hud.alert }),
  lifetimeMs: 800,
  motion: { rise: 24, easing: "easeOut" },
  fade: { startMs: 400 },
  spawnScatter: { radius: 0 },
});

export default defineMod({
  name: "text-shadow-fixture",
  id: "postretro.text-shadow-fixture",
  version: "dev",
  theme,
  // The fixture's own tree is its front end, so running the mod shows it.
  frontend: { menuTree: textShadows.name, camera: { position: [0, 0, 0], yaw: 0, pitch: 0 } },
  uiTrees: [textShadows],
  presentationTemplates: [damageNumber],
});
