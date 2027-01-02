// What the player sees of it: counts, prompts and the shop's menu, and the key
// that trades. Luau twin: hud.luau.

import { configureCommand, getGameState, read } from "postretro";
import {
  Bar, Button, CLOSE_DIALOG_ACTION, Glyph, HStack, Text, Tree, VStack, defineUiTree, stateCompare, stateEquals,
} from "postretro/ui";
import { cash, shells } from "./items";
import {
  askRespawn, buyFieldKit, buyShells, buyShotgun, raiseVigor, sellShells, shellsPrice, vigorPrice,
} from "./shop";

const { player } = getGameState();
const { action, trade } = player;

// Recipe: tap E to pick up, hold E for a second to trade when full. Beside a
// downed teammate, E revives and never trades.
export const holdToTrade = configureCommand("trade_wieldable", {
  label: "Trade weapon",
  keyboardMouse: [{ input: "KeyE", activator: "hold", threshold: 1 }], // seconds
  gamepad: [{ input: "west", activator: "hold", threshold: 1 }],
});

const cashCounter = Text({ content: "", bind: cash.current });
const chargeBar = Bar({
  bind: player.ammoReserve,
  max: player.ammoReserveMax,
  fill: [0.3, 0.6, 1, 1],
  background: [0.1, 0.1, 0.1, 1],
  visibleWhen: stateEquals(player.weaponFeed, "direct"),
});
const itemPrompt = HStack({ visibleWhen: stateEquals(action.kind, "item") }, [
  Glyph({ command: "use" }),
  Text({ content: "", bind: action.label }),
  HStack({ visibleWhen: stateCompare(action.price, "greaterThan", 0) }, [
    Text({ content: "", bind: action.price }),
    // This shop only takes cash. With more currencies, test `action.priceResource` too.
    Text({ content: "CAN'T AFFORD", color: [1, 0.3, 0.3, 1], visibleWhen: read(action.price).gt(read(cash.current)) }),
  ]),
]);
const revivePrompt = HStack({ visibleWhen: stateEquals(player.assistAvailable, true) }, [
  Glyph({ command: "assist" }),
  Text({ content: "REVIVE" }),
]);
// Hidden beside a downed teammate, where E revives.
const tradePrompt = HStack({ visibleWhen: stateEquals(player.assistAvailable, false) }, [
  HStack({ visibleWhen: stateEquals(trade.available, true) }, [
    Text({ content: "HOLD" }),
    Glyph({ command: "trade_wieldable" }),
    Text({ content: "", bind: trade.label }),
    Text({ content: "", bind: trade.price, visibleWhen: stateCompare(trade.price, "greaterThan", 0) }),
  ]),
]);

// The shop menu's button, off at full shells, whatever the belt allows today.
const buyShellsButton = Button({
  id: "buyShells",
  label: `8 shells, ${shellsPrice} cash`,
  onPress: buyShells,
  disabled: read(shells.current).ge(read(shells.max)).or(read(cash.current).lt(shellsPrice)),
});
const raiseVigorRow = HStack({}, [
  Button({ id: "raiseVigor", label: "Raise vigor", onPress: raiseVigor }),
  Text({ content: "", bind: vigorPrice }),
]);

export const hud = defineUiTree({
  name: "hud",
  alwaysOn: true,
  tree: Tree(
    { anchor: "bottom", offset: [0, -24] },
    VStack({ gap: 4 }, [itemPrompt, tradePrompt, revivePrompt, chargeBar, cashCounter]),
  ),
});
export const shopMenu = defineUiTree({
  name: "shop",
  tree: Tree(
    { anchor: "center", offset: [0, 0], captureMode: "capture", initialFocus: "buyShells" },
    VStack({ gap: 8, focus: { policy: "linear" } }, [
      buyShellsButton,
      Button({ id: "sellShells", label: "Sell 8 shells", onPress: sellShells }),
      Button({ id: "buyShotgun", label: "Shotgun, 400 cash", onPress: buyShotgun }),
      Button({ id: "buyFieldKit", label: "Field kit, 120 cash", onPress: buyFieldKit }),
      raiseVigorRow,
      Button({ id: "close", label: "Leave", onPress: CLOSE_DIALOG_ACTION }),
    ]),
  ),
});
export const deathScreen = defineUiTree({
  name: "death",
  tree: Tree(
    { anchor: "center", offset: [0, 0], captureMode: "capture", initialFocus: "respawn" },
    VStack({ gap: 8, focus: { policy: "linear" } }, [
      Button({ id: "respawn", label: "Respawn", onPress: askRespawn }),
    ]),
  ),
});
