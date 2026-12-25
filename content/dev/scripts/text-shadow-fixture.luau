-- Text shadow fixture, the Luau twin of `text-shadow-fixture.ts`: the engine's
-- tests run both and expect the same mod.

local Postretro = require("postretro")
local UI = require("postretro/ui")

local theme = UI.defineTheme({
  color = { panel = { default = { 0.02, 0.03, 0.04, 0.92 } } },
  textShadow = {
    default = { color = { 0, 0, 0, 0.9 }, outline = 1, blur = 4, strength = 1.6 }, -- the engine's values
    hud = {
      alert = { color = { 0.2, 0, 0, 1 }, outline = 2, blur = 6, offset = { 0, 2 } }, -- groups nest
    },
  },
})
local tokens = UI.getDesignTokens(theme)
local color, textShadow = tokens.color, tokens.textShadow

local textShadows = UI.defineUiTree({
  name = "textShadows.fixture",
  tree = UI.Tree({
    anchor = "center",
    offset = { 0, 0 },
    captureMode = "capture",
    accessibleName = "Text shadows",
    role = "group",
  }, UI.VStack({ gap = 12, localState = { scope = "fixture", cells = { brightness = 0.5 } } }, {
    UI.Text({ content = "OPEN SEATS 2" }), -- bare: `default`
    UI.VStack({ fill = color.panel.default }, { UI.Text({ content = "AMMO" }) }), -- on a fill: none
    UI.Text({ content = "LOW AMMO", textShadow = textShadow.hud.alert }), -- a token, fill or not
    UI.Text({ content = "NEW", textShadow = { color = { 0, 0, 0, 1 }, outline = 1 } }), -- outline only
    UI.Text({ content = "watermark", textShadow = "none" }), -- opt out
    UI.Button({ id = "resume", label = "Resume", onPress = "ui.dismiss", textShadow = textShadow.hud.alert }),
    UI.Slider({
      id = "brightness",
      label = "Brightness",
      bind = { ["local"] = "brightness" },
      min = 0,
      max = 1,
      step = 0.1,
      textShadow = "none",
    }),
    -- A widget's own shadow may take its color from the theme.
    UI.Glyph({ command = "nav_confirm", textShadow = { color = color.panel.default, blur = 8, strength = 2 } }),
  })),
})

local damageNumber = UI.definePresentationTemplate("damageNumber", {
  root = UI.Text({ content = "42", textShadow = textShadow.hud.alert }),
  lifetimeMs = 800,
  motion = { rise = 24, easing = "easeOut" },
  fade = { startMs = 400 },
  spawnScatter = { radius = 0 },
})

return Postretro.defineMod({
  name = "text-shadow-fixture",
  id = "postretro.text-shadow-fixture",
  version = "dev",
  theme = theme,
  -- The fixture's own tree is its front end, so running the mod shows it.
  frontend = { menuTree = textShadows.name, camera = { position = { 0, 0, 0 }, yaw = 0, pitch = 0 } },
  uiTrees = { textShadows },
  presentationTemplates = { damageNumber },
})
