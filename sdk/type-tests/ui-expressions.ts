import { read, runtime, type RuntimeValue } from "postretro";
import { Bar, Button, Panel, Slider, Text, VStack, getGameState, stateEquals } from "postretro/ui";

const { player } = getGameState();
const color: [number, number, number, number] = [1, 1, 1, 1];
const half = read(player.health).times(2).le(read(player.maxHealth));
const raw: RuntimeValue = runtime.ge(runtime.read("player.health"), 50);

const conditions = Button({
  id: "buy",
  label: "Buy",
  onPress: "buy",
  selected: half,
  checked: raw,
  bind: half.not(),
  visibleWhen: half,
  disabled: half.or(read(player.health).lt(5)),
  valueText: [{ when: [half, stateEquals(player.lifeState, "down")], text: "Half" }],
});
const sliderOff = Slider({ id: "s", label: "S", bind: { local: "c" }, min: 0, max: 1, step: 0.1, disabled: raw });
const stack = VStack({ visibleWhen: half }, [conditions, sliderOff]);

const shown = Text({ content: "-", bind: read(player.health).minus(1) });
const formatted = Text({
  content: "-",
  bind: { ...runtime.add(runtime.read("player.health"), 1), format: "{} HP", decimalPlaces: 0 },
});
const bar = Bar({ bind: read(player.health), max: read(player.maxHealth).times(2), fill: color, background: color });

// @ts-expect-error A condition is a Bool expression.
const numberCondition = Text({ content: "x", visibleWhen: read(player.health) });
// @ts-expect-error `disabled` is a boolean or a Bool expression.
const numberDisabled = Button({ id: "a", label: "A", onPress: "a", disabled: read(player.health) });
// @ts-expect-error A plain `Predicate` does not fit `disabled`.
const predicateDisabled = Button({ id: "a", label: "A", onPress: "a", disabled: stateEquals(player.lifeState, "down") });
// @ts-expect-error A text shows a Number expression.
const boolBind = Text({ content: "x", bind: half });
// @ts-expect-error A bar's `max` is a number.
const boolMax = Bar({ bind: player.health, max: half, fill: color, background: color });
// @ts-expect-error A panel's fill is a color, which no expression yields.
const panelBind = Panel({ fill: color, bind: read(player.health) });

export { stack, shown, formatted, bar, numberCondition, numberDisabled, predicateDisabled, boolBind, boolMax, panelBind };
