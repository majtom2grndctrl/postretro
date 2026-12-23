// Font weight and style fixture: a `strong` title and an italic line over
// `regular` text, in the engine's family and in a family with a file for each
// weight and style.
//
// A review and test fixture. The dev mod does not import it; the engine's tests
// run it as a mod of its own, rooted at `content/dev` for its font files.

import { defineMod } from "postretro";
import { HStack, Text, Tree, VStack, defineTheme, defineUiTree, getDesignTokens } from "postretro/ui";

const theme = defineTheme({
  color: {
    fixture: {
      panel: [0.01, 0.015, 0.02, 1],
      text: [0.82, 0.95, 0.98, 1],
    },
  },
  font: {
    primary: "Inter",
    mono: "JetBrains Mono",
    sign: "Chakra",
    uprightSign: "Chakra Upright",
    plainSign: "Chakra Plain",
  },
  fontWeight: {
    regular: 400,
    strong: 700,
    hud: { value: 600 },
  },
});
const { color, font, fontWeight } = getDesignTokens(theme);

const TITLE = "NIGHT SHIFT";
const LINE = "The gate is shut.";

type Font = typeof font.primary;

// The title at both weights, then the line upright, italic and bold italic.
const column = (family: Font) =>
  VStack({ gap: 6 }, [
    Text({ content: TITLE, fontSize: 32, font: family, color: color.fixture.text, fontWeight: fontWeight.strong }),
    Text({ content: TITLE, fontSize: 32, font: family, color: color.fixture.text }),
    Text({ content: LINE, font: family, color: color.fixture.text, fontStyle: "normal" }),
    Text({ content: LINE, font: family, color: color.fixture.text, fontStyle: "italic" }),
    Text({
      content: LINE,
      font: family,
      color: color.fixture.text,
      fontWeight: fontWeight.strong,
      fontStyle: "italic",
    }),
  ]);

export const fontWeights = defineUiTree({
  name: "fontWeights.fixture",
  tree: Tree(
    { anchor: "center", offset: [0, 0], captureMode: "capture", accessibleName: "Font weights", role: "group" },
    VStack({ gap: 18, padding: 24, fill: color.fixture.panel }, [
      HStack({ gap: 48 }, [column(font.primary), column(font.sign)]),
      Text({
        content: "87 / 120",
        font: font.mono,
        color: color.fixture.text,
        fontWeight: fontWeight.hud.value,
      }),
      // A one-off number: a theme cannot restyle it.
      Text({ content: "NEW", color: color.fixture.text, fontWeight: 650 }),
      // No italic file: the upright one draws slanted.
      Text({ content: LINE, font: font.uprightSign, color: color.fixture.text, fontStyle: "italic" }),
      // One file and no bold: `strong` draws the nearest weight.
      Text({ content: LINE, font: font.plainSign, color: color.fixture.text, fontWeight: fontWeight.strong }),
      // The padding keeps the slanted last letter inside the scroll clip.
      VStack({ scroll: { maxHeight: 72 }, padding: 8, gap: 4 }, [
        Text({ content: "Half of staff", font: font.sign, color: color.fixture.text, fontStyle: "italic" }),
        Text({ content: "Half of staff", color: color.fixture.text, fontStyle: "italic" }),
        Text({ content: "Half of staff", font: font.mono, color: color.fixture.text, fontStyle: "italic" }),
      ]),
    ]),
  ),
});

export default defineMod({
  name: "font-weight-fixture",
  id: "postretro.font-weight-fixture",
  version: "dev",
  theme,
  fonts: {
    Chakra: {
      normal: {
        400: "fonts/chakra-petch/ChakraPetch-Regular.ttf",
        700: "fonts/chakra-petch/ChakraPetch-Bold.ttf",
      },
      italic: {
        400: "fonts/chakra-petch/ChakraPetch-Italic.ttf",
        700: "fonts/chakra-petch/ChakraPetch-BoldItalic.ttf",
      },
    },
    "Chakra Upright": {
      400: "fonts/chakra-petch/ChakraPetch-Regular.ttf",
      700: "fonts/chakra-petch/ChakraPetch-Bold.ttf",
    },
    "Chakra Plain": "fonts/chakra-petch/ChakraPetch-Regular.ttf",
  },
  // The fixture's own tree is its front end, so running the mod shows it.
  frontend: { menuTree: fontWeights.name, camera: { position: [0, 0, 0], yaw: 0, pitch: 0 } },
  uiTrees: [fontWeights],
});
