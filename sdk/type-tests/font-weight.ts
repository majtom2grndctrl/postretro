import { defineMod } from "postretro";
import type { FontFiles, ModManifest } from "postretro";
import { Text, defineTheme, getDesignTokens } from "postretro/ui";

const theme = defineTheme({
  font: { primary: "Inter", mono: "JetBrains Mono", story: "Chronicle" },
  fontWeight: { regular: 400, strong: 700, hud: { value: 600 } },
});
const { font, fontWeight } = getDesignTokens(theme);

const texts = [
  Text({ content: "PAUSED", fontSize: 28, fontWeight: fontWeight.strong }),
  Text({ content: "87", font: font.mono, fontWeight: fontWeight.hud.value }),
  Text({ content: "The gate is shut.", font: font.story, fontStyle: "italic" }),
  Text({ content: "NEW", fontWeight: 650 }),
  Text({ content: "Ammo", fontStyle: "normal" }),
];

const chronicle: FontFiles = { 400: "fonts/chronicle.ttf", 700: "fonts/chronicle-bold.ttf" };
const mod = defineMod({
  name: "Font weight",
  id: "font-weight",
  version: "1.0.0",
  theme,
  fonts: {
    Grotesk: "fonts/grotesk-variable.ttf",
    Pixel: { 400: "fonts/pixel.ttf", 700: "fonts/pixel-bold.ttf" },
    Chronicle: { normal: chronicle, italic: { 400: "fonts/chronicle-italic.ttf" } },
    Upright: { normal: "fonts/upright.ttf" },
  },
});

// A theme without weights stays a valid manifest theme.
const plainTheme = defineTheme({ font: { primary: "Inter" } });
const plain = defineMod({ name: "Plain", id: "plain", version: "1.0.0", theme: plainTheme });

// @ts-expect-error A font token is not a weight token.
const fontAsWeight = Text({ content: "x", fontWeight: font.primary });
// @ts-expect-error A weight token is not a font token.
const weightAsFont = Text({ content: "x", font: fontWeight.strong });
// @ts-expect-error A weight is a token or a number, never a token's name.
const rawStringWeight = Text({ content: "x", fontWeight: "strong" });
// @ts-expect-error Text is upright or italic.
const unknownStyle = Text({ content: "x", fontStyle: "oblique" });
// @ts-expect-error Weights are declared under the singular `fontWeight` group.
const pluralGroup = defineTheme({ fontWeights: { strong: 700 } });
// @ts-expect-error A weight key is a number, not a name.
const namedWeight: ModManifest["fonts"] = { Pixel: { bold: "fonts/b.ttf" } };

export { texts, mod, plain, fontAsWeight, weightAsFont, rawStringWeight, unknownStyle, pluralGroup, namedWeight };
