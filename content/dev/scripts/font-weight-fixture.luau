-- Font weight and style fixture, the Luau twin of `font-weight-fixture.ts`: the
-- engine's tests run both and expect the same mod.

local Postretro = require("postretro")
local UI = require("postretro/ui")

local theme = UI.defineTheme({
  color = {
    fixture = {
      panel = { 0.01, 0.015, 0.02, 1 },
      text = { 0.82, 0.95, 0.98, 1 },
    },
  },
  font = {
    primary = "Inter",
    mono = "JetBrains Mono",
    sign = "Chakra",
    uprightSign = "Chakra Upright",
    plainSign = "Chakra Plain",
  },
  fontWeight = {
    regular = 400,
    strong = 700,
    hud = { value = 600 },
  },
})
local tokens = UI.getDesignTokens(theme)
local color, font, fontWeight = tokens.color, tokens.font, tokens.fontWeight

local TITLE = "NIGHT SHIFT"
local LINE = "The gate is shut."

-- The title at both weights, then the line upright, italic and bold italic.
local function column(family)
  return UI.VStack({ gap = 6 }, {
    UI.Text({ content = TITLE, fontSize = 32, font = family, color = color.fixture.text, fontWeight = fontWeight.strong }),
    UI.Text({ content = TITLE, fontSize = 32, font = family, color = color.fixture.text }),
    UI.Text({ content = LINE, font = family, color = color.fixture.text, fontStyle = "normal" }),
    UI.Text({ content = LINE, font = family, color = color.fixture.text, fontStyle = "italic" }),
    UI.Text({
      content = LINE,
      font = family,
      color = color.fixture.text,
      fontWeight = fontWeight.strong,
      fontStyle = "italic",
    }),
  })
end

local fontWeights = UI.defineUiTree({
  name = "fontWeights.fixture",
  tree = UI.Tree({
    anchor = "center",
    offset = { 0, 0 },
    captureMode = "capture",
    accessibleName = "Font weights",
    role = "group",
  }, UI.VStack({ gap = 18, padding = 24, fill = color.fixture.panel }, {
    UI.HStack({ gap = 48 }, { column(font.primary), column(font.sign) }),
    UI.Text({
      content = "87 / 120",
      font = font.mono,
      color = color.fixture.text,
      fontWeight = fontWeight.hud.value,
    }),
    -- A one-off number: a theme cannot restyle it.
    UI.Text({ content = "NEW", color = color.fixture.text, fontWeight = 650 }),
    -- No italic file: the upright one draws slanted.
    UI.Text({ content = LINE, font = font.uprightSign, color = color.fixture.text, fontStyle = "italic" }),
    -- One file and no bold: `strong` draws the nearest weight.
    UI.Text({ content = LINE, font = font.plainSign, color = color.fixture.text, fontWeight = fontWeight.strong }),
    -- The padding keeps the slanted last letter inside the scroll clip.
    UI.VStack({ scroll = { maxHeight = 72 }, padding = 8, gap = 4 }, {
      UI.Text({ content = "Half of staff", font = font.sign, color = color.fixture.text, fontStyle = "italic" }),
      UI.Text({ content = "Half of staff", color = color.fixture.text, fontStyle = "italic" }),
      UI.Text({ content = "Half of staff", font = font.mono, color = color.fixture.text, fontStyle = "italic" }),
    }),
  })),
})

return Postretro.defineMod({
  name = "font-weight-fixture",
  id = "postretro.font-weight-fixture",
  version = "dev",
  theme = theme,
  fonts = {
    Chakra = {
      normal = {
        [400] = "fonts/chakra-petch/ChakraPetch-Regular.ttf",
        [700] = "fonts/chakra-petch/ChakraPetch-Bold.ttf",
      },
      italic = {
        [400] = "fonts/chakra-petch/ChakraPetch-Italic.ttf",
        [700] = "fonts/chakra-petch/ChakraPetch-BoldItalic.ttf",
      },
    },
    ["Chakra Upright"] = {
      [400] = "fonts/chakra-petch/ChakraPetch-Regular.ttf",
      [700] = "fonts/chakra-petch/ChakraPetch-Bold.ttf",
    },
    ["Chakra Plain"] = "fonts/chakra-petch/ChakraPetch-Regular.ttf",
  },
  -- The fixture's own tree is its front end, so running the mod shows it.
  frontend = { menuTree = fontWeights.name, camera = { position = { 0, 0, 0 }, yaw = 0, pitch = 0 } },
  uiTrees = { fontWeights },
})
