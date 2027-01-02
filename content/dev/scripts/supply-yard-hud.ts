// What a player sees of items: the action and trade prompts, which any map can
// show, and the supply yard's own panels, captions and shop menu.
// See: docs/scripting-reference.md (Items)

import { getGameState, read } from "postretro";
import {
  Bar,
  Button,
  CLOSE_DIALOG_ACTION,
  Glyph,
  HStack,
  Text,
  Tree,
  VStack,
  bindState,
  defineUiTree,
  getDesignTokens,
  stateCompare,
  stateEquals,
} from "postretro/ui";
import { armor } from "./defenses";
import { hudTheme } from "./hud";
import { cash, plasma, shellsBuck } from "./resources";
import {
  PATCH_UP_PRICE,
  SHELLS_PRICE,
  VAULT_PRICE,
  buyYardPatchUp,
  buyYardShells,
  sellYardShells,
  yardStore,
} from "./supply-yard-items";

const { occupancy, player } = getGameState();
const { action, trade } = player;
const { color, spacing } = getDesignTokens(hudTheme);

const FONT_SIZE = 20;

const itemPrompt = HStack(
  { gap: spacing.hud.gap, align: "center", visibleWhen: stateEquals(action.kind, "item") },
  [
    Glyph({ command: "use" }),
    Text({ content: "", fontSize: FONT_SIZE, bind: action.label }),
    HStack(
      { gap: spacing.hud.gap, align: "center", visibleWhen: stateCompare(action.price, "greaterThan", 0) },
      [
        Text({ content: "", fontSize: FONT_SIZE, bind: action.price }),
        Text({ content: "", fontSize: FONT_SIZE, bind: action.priceResource }),
        // The dev mod prices everything in cash.
        Text({
          content: "CAN'T AFFORD",
          fontSize: FONT_SIZE,
          color: color.critical,
          visibleWhen: read(action.price).gt(read(cash.current)),
        }),
      ],
    ),
  ],
);
const usePrompt = HStack(
  { gap: spacing.hud.gap, align: "center", visibleWhen: stateEquals(action.kind, "use") },
  [Glyph({ command: "use" }), Text({ content: "Use", fontSize: FONT_SIZE })],
);
// Hidden beside a downed teammate, where the key revives.
const tradePrompt = HStack({ visibleWhen: stateEquals(player.assistAvailable, false) }, [
  HStack(
    { gap: spacing.hud.gap, align: "center", visibleWhen: stateEquals(trade.available, true) },
    [
      Text({ content: "Hold", fontSize: FONT_SIZE }),
      Glyph({ command: "trade_wieldable" }),
      Text({ content: "", fontSize: FONT_SIZE, bind: bindState(trade.label, { format: "Trade for {}" }) }),
      HStack(
        { gap: spacing.hud.gap, align: "center", visibleWhen: stateCompare(trade.price, "greaterThan", 0) },
        [
          Text({ content: "", fontSize: FONT_SIZE, bind: trade.price }),
          Text({ content: "", fontSize: FONT_SIZE, bind: trade.priceResource }),
        ],
      ),
    ],
  ),
]);

// What the action key and the trade key would do right now, under the reticle.
export const itemPrompts = defineUiTree({
  name: "hud.itemPrompts",
  alwaysOn: true,
  tree: Tree(
    { anchor: "center", offset: [0, 156] },
    VStack({ gap: spacing.hud.rowGap, align: "center" }, [itemPrompt, usePrompt, tradePrompt]),
  ),
});

const armorBar = Bar({
  bind: armor.current,
  max: armor.capacity,
  width: 160,
  height: 12,
  fill: [0.9, 0.7, 0.2, 1],
  background: color.hud.health.background,
});
const count = (name: string, slot: typeof cash.current) =>
  Text({ content: "", fontSize: 16, bind: bindState(slot, { format: `${name} {}` }) });

// What the player carries. The charge bar is the weapon panel's own
// (scripts/hud.ts), shown with a plasma weapon in hand.
export const yardCarried = defineUiTree({
  name: "supplyYard.carried",
  alwaysOn: true,
  tree: Tree(
    { anchor: "left", offset: [24, 0] },
    VStack({ gap: spacing.hud.rowGap, padding: spacing.hud.padding, align: "start", fill: color.hud.panel }, [
      count("Cash", cash.current),
      count("Shells", shellsBuck.current),
      count("Plasma", plasma.current),
      Text({ content: "", fontSize: 16, bind: bindState(yardStore.keys, { format: "Keys {}" }) }),
      HStack({ gap: spacing.hud.gap }, [
        Text({ content: "", fontSize: 16, bind: bindState(player.weaponSlots.current, { format: "Weapons {}" }) }),
        Text({ content: "", fontSize: 16, bind: bindState(player.weaponSlots.max, { format: "of {}" }) }),
      ]),
      Text({ content: "Armour", fontSize: 16 }),
      armorBar,
    ]),
  ),
});

// One caption a room: what it holds and what to try. The tag is that of the
// trigger filling the room on the map.
const rooms: readonly (readonly [tag: string, title: string, hint: string])[] = [
  ["yard_room_start", "START", "One plasma rifle each. Empty it to see its charge come back."],
  ["yard_room_clinic", "CLINIC", "The red pad hurts. Medkit and armour wait until they would help."],
  ["yard_room_ammo", "AMMO", "Shells once, plasma once, and a crate of shells that never runs out."],
  ["yard_room_cash", "CASH", "One of you takes it, everyone is paid. The far stack comes back."],
  ["yard_room_pile", "PILE", "Look from weapon to weapon: the prompt follows. Hold the key to trade."],
  ["yard_room_key", "KEY", "Take the key, and mind the west wall."],
  ["yard_room_shelf", "SHELF AND MACHINE", `Armour 100, launcher 5000. The machine: 8 shells for ${SHELLS_PRICE}.`],
  ["yard_room_delivery", "DELIVERY", "The button brings cash. It brings no second stack beside the first."],
  ["yard_room_shop", "SHOP", "Use the counter for its menu."],
  ["yard_room_toll", "VAULT DOOR", `Use the panel. Any one of you pays ${VAULT_PRICE}, and it opens for all.`],
  ["yard_room_vault", "VAULT", "Paid for."],
];
export const yardCaptions = defineUiTree({
  name: "supplyYard.captions",
  alwaysOn: true,
  tree: Tree(
    { anchor: "top", offset: [0, 64] },
    VStack(
      { align: "center" },
      rooms.map(([tag, title, hint]) =>
        VStack({ gap: 2, align: "center", visibleWhen: stateEquals(occupancy.tag(tag).inside, true) }, [
          Text({ content: title, fontSize: 22 }),
          Text({ content: hint, fontSize: 16 }),
        ]),
      ),
    ),
  ),
});

// Opened for whoever uses the counter. Shells go dark when they would be
// refused; the other buttons may be pressed for nothing, and then buzz.
export const yardShopMenu = defineUiTree({
  name: "supplyYardShop",
  tree: Tree(
    {
      anchor: "center",
      offset: [0, 0],
      captureMode: "capture",
      initialFocus: "buyShells",
      accessibleName: "Shop",
    },
    VStack(
      { gap: 8, padding: 16, align: "stretch", fill: color.hud.panel, focus: { policy: "linear" } },
      [
        Text({ content: "", fontSize: FONT_SIZE, bind: bindState(cash.current, { format: "Your cash: {}" }) }),
        Button({
          id: "buyShells",
          label: `8 shells, ${SHELLS_PRICE} cash`,
          onPress: buyYardShells,
          disabled: read(shellsBuck.current)
            .ge(read(shellsBuck.max))
            .or(read(cash.current).lt(SHELLS_PRICE)),
        }),
        Button({ id: "sellShells", label: "Sell 8 shells for 25", onPress: sellYardShells }),
        Button({
          id: "patchUp",
          label: `Health and armour, ${PATCH_UP_PRICE} cash`,
          onPress: buyYardPatchUp,
        }),
        Button({ id: "close", label: "Leave", onPress: CLOSE_DIALOG_ACTION }),
      ],
    ),
  ),
});
