import { defineMod } from "postretro";
import type { ModManifest } from "postretro";
import { Button, Glyph, Panel, Slider, Text, defineTheme, getDesignTokens } from "postretro/ui";
import type { TextShadow, TextShadowProp, ThemeTextShadow } from "postretro/ui";

const alarm: ThemeTextShadow = { color: [0.2, 0, 0, 1], outline: 2, blur: 6, offset: [0, 2] };
const theme = defineTheme({
  color: { panel: { default: [0.02, 0.03, 0.04, 0.92] } },
  font: { primary: "Inter" },
  textShadow: {
    default: { color: [0, 0, 0, 0.9], outline: 1, blur: 4, strength: 1.6 },
    hud: { alert: alarm, quiet: { color: [0, 0, 0, 0.5] } },
    // A group may be called `none`. Only a token may not.
    none: { ever: { color: [0, 0, 0, 1] } },
  },
});
const { color, font, textShadow } = getDesignTokens(theme);

const outlined: TextShadow = { color: [0, 0, 0, 1], outline: 1 };
const choice: TextShadowProp = "none";
// A theme's shadow is a widget's too, and so is a readonly one.
const shared: TextShadow = alarm;
const frozen = { color: [0, 0, 0, 1], offset: [0, 2] } as const;
const widgets = [
  Text({ content: "OPEN SEATS 2" }),
  Text({ content: "LOW AMMO", textShadow: textShadow.hud.alert }),
  Text({ content: "NEW", textShadow: outlined }),
  Text({ content: "TINTED", textShadow: { color: color.panel.default, blur: 4 } }),
  Text({ content: "watermark", textShadow: choice }),
  Text({ content: "ALARM", textShadow: alarm }),
  Text({ content: "SHARED", textShadow: shared }),
  Button({ id: "quit", label: "Quit", onPress: "quit", textShadow: frozen }),
  Button({ id: "play", label: "Play", onPress: "start", textShadow: textShadow.default }),
  Slider({ id: "health", label: "Health", bind: { local: "health" }, min: 0, max: 1, step: 0.1, textShadow: "none" }),
  Glyph({ command: "nav_confirm", textShadow: { color: [0, 0, 0, 1] } }),
];

const mod = defineMod({ name: "Text shadow", id: "text-shadow", version: "1.0.0", theme });
const flat: ModManifest["theme"] = { textShadows: { "hud.alert": alarm } };

// A theme without shadows stays a valid manifest theme.
const plainTheme = defineTheme({ font: { primary: "Inter" } });
const plain = defineMod({ name: "Plain", id: "plain", version: "1.0.0", theme: plainTheme });

// @ts-expect-error A font token is not a shadow token.
const fontAsShadow = Text({ content: "x", textShadow: font.primary });
// @ts-expect-error A color token is a shadow's color, not a shadow.
const colorAsShadow = Text({ content: "x", textShadow: color.panel.default });
// @ts-expect-error A shadow token is not a color token.
const shadowAsColor = Text({ content: "x", color: textShadow.default });
// @ts-expect-error A group of shadows is not a shadow.
const groupAsShadow = Text({ content: "x", textShadow: textShadow.hud });
// @ts-expect-error The theme declares no such token.
const unknownToken = Text({ content: "x", textShadow: textShadow.hud.missing });
// @ts-expect-error The only string is "none", never a token's name.
const rawString = Button({ id: "b", label: "x", onPress: "start", textShadow: "default" });
// @ts-expect-error A shadow needs a color.
const noColor = Glyph({ command: "nav_confirm", textShadow: { outline: 1 } });
// @ts-expect-error A misspelled field is not ignored.
const misspelled = Text({ content: "x", textShadow: { color: [0, 0, 0, 1], outlin: 1 } });
// @ts-expect-error `offset` has two axes.
const flatOffset = Text({ content: "x", textShadow: { color: [0, 0, 0, 1], offset: 2 } });
// @ts-expect-error A panel draws no text.
const onPanel = Panel({ fill: [0, 0, 0, 1], textShadow: "none" });
// @ts-expect-error Shadows are declared under the singular `textShadow` group.
const pluralGroup = defineTheme({ textShadows: { default: { color: [0, 0, 0, 1] } } });
// @ts-expect-error A theme shadow needs a color too.
const themeNoColor = defineTheme({ textShadow: { default: { outline: 1 } } });
// @ts-expect-error A theme shadow's color is a literal, not a token.
const themeTokenColor = defineTheme({ textShadow: { default: { color: color.panel.default } } });
// @ts-expect-error `color` is a shadow's own field, so no token may take the name.
const tokenNamedColor = defineTheme({ textShadow: { color: { color: [0, 0, 0, 1] } } });
// @ts-expect-error Nor may a token in a group.
const nestedNamedColor = defineTheme({ textShadow: { hud: { color: { color: [0, 0, 0, 1] } } } });
// @ts-expect-error `"none"` already means no shadow.
const tokenNamedNone = defineTheme({ textShadow: { none: { color: [0, 0, 0, 1] } } });

export { widgets, mod, flat, plain, fontAsShadow, colorAsShadow, shadowAsColor, groupAsShadow, unknownToken, rawString, noColor, misspelled, flatOffset, onPanel, pluralGroup, themeNoColor, themeTokenColor, tokenNamedColor, nestedNamedColor, tokenNamedNone };
