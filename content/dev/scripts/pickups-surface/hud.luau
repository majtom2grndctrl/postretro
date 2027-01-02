--!strict
-- Luau twin of `hud.ts`.

local Postretro = require("postretro")
local UI = require("postretro/ui")
local Items = require("./scripts/pickups-surface/items.luau")
local Shop = require("./scripts/pickups-surface/shop.luau")

local read = Postretro.read
local player = Postretro.getGameState().player
local action, trade = player.action, player.trade
local cash, shells = Items.cash, Items.shells

-- Recipe: tap E to pick up, hold E for a second to trade when full. Beside a
-- downed teammate, E revives and never trades.
local holdToTrade = Postretro.configureCommand("trade_wieldable", {
  label = "Trade weapon",
  keyboardMouse = { { input = "KeyE", activator = "hold", threshold = 1 } }, -- seconds
  gamepad = { { input = "west", activator = "hold", threshold = 1 } },
})

local cashCounter = UI.Text({ content = "", bind = cash.current })
local chargeBar = UI.Bar({
  bind = player.ammoReserve,
  max = player.ammoReserveMax,
  fill = { 0.3, 0.6, 1, 1 },
  background = { 0.1, 0.1, 0.1, 1 },
  visibleWhen = UI.stateEquals(player.weaponFeed, "direct"),
})
local itemPrompt = UI.HStack({ visibleWhen = UI.stateEquals(action.kind, "item") }, {
  UI.Glyph({ command = "use" }),
  UI.Text({ content = "", bind = action.label }),
  UI.HStack({ visibleWhen = UI.stateCompare(action.price, "greaterThan", 0) }, {
    UI.Text({ content = "", bind = action.price }),
    -- This shop only takes cash. With more currencies, test `action.priceResource` too.
    UI.Text({
      content = "CAN'T AFFORD",
      color = { 1, 0.3, 0.3, 1 },
      visibleWhen = read(action.price):gt(read(cash.current)),
    }),
  }),
})
local revivePrompt = UI.HStack({ visibleWhen = UI.stateEquals(player.assistAvailable, true) }, {
  UI.Glyph({ command = "assist" }),
  UI.Text({ content = "REVIVE" }),
})
-- Hidden beside a downed teammate, where E revives.
local tradePrompt = UI.HStack({ visibleWhen = UI.stateEquals(player.assistAvailable, false) }, {
  UI.HStack({ visibleWhen = UI.stateEquals(trade.available, true) }, {
    UI.Text({ content = "HOLD" }),
    UI.Glyph({ command = "trade_wieldable" }),
    UI.Text({ content = "", bind = trade.label }),
    UI.Text({ content = "", bind = trade.price, visibleWhen = UI.stateCompare(trade.price, "greaterThan", 0) }),
  }),
})

-- The shop menu's button, off at full shells, whatever the belt allows today.
-- `or` is a Luau keyword, so boolean composition uses the bracket spelling.
local full = read(shells.current):ge(read(shells.max))
local buyShellsButton = UI.Button({
  id = "buyShells",
  label = `8 shells, {Shop.shellsPrice} cash`,
  onPress = Shop.buyShells,
  disabled = full["or"](full, read(cash.current):lt(Shop.shellsPrice)),
})
local raiseVigorRow = UI.HStack({}, {
  UI.Button({ id = "raiseVigor", label = "Raise vigor", onPress = Shop.raiseVigor }),
  UI.Text({ content = "", bind = Shop.vigorPrice }),
})

local hud = UI.defineUiTree({
  name = "hud",
  alwaysOn = true,
  tree = UI.Tree(
    { anchor = "bottom", offset = { 0, -24 } },
    UI.VStack({ gap = 4 }, { itemPrompt, tradePrompt, revivePrompt, chargeBar, cashCounter })
  ),
})
local shopMenu = UI.defineUiTree({
  name = "shop",
  tree = UI.Tree(
    { anchor = "center", offset = { 0, 0 }, captureMode = "capture", initialFocus = "buyShells" },
    UI.VStack({ gap = 8, focus = { policy = "linear" } }, {
      buyShellsButton,
      UI.Button({ id = "sellShells", label = "Sell 8 shells", onPress = Shop.sellShells }),
      UI.Button({ id = "buyShotgun", label = "Shotgun, 400 cash", onPress = Shop.buyShotgun }),
      UI.Button({ id = "buyFieldKit", label = "Field kit, 120 cash", onPress = Shop.buyFieldKit }),
      raiseVigorRow,
      UI.Button({ id = "close", label = "Leave", onPress = UI.CLOSE_DIALOG_ACTION }),
    })
  ),
})
local deathScreen = UI.defineUiTree({
  name = "death",
  tree = UI.Tree(
    { anchor = "center", offset = { 0, 0 }, captureMode = "capture", initialFocus = "respawn" },
    UI.VStack({ gap = 8, focus = { policy = "linear" } }, {
      UI.Button({ id = "respawn", label = "Respawn", onPress = Shop.askRespawn }),
    })
  ),
})

return { holdToTrade = holdToTrade, hud = hud, shopMenu = shopMenu, deathScreen = deathScreen }
