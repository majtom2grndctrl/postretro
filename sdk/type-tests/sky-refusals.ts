// Each mistake here must fail `tsc -p sdk/type-tests`.
import { defineSkyControl, defineSkyLayer, drivenBy, horizonLayer, overheadLayer, streak } from "postretro/sky";
import type { OverheadLayer, SkyControl } from "postretro/sky";
import { clouds, power } from "./sky/skies/controls";
import { cloudDeck } from "./sky/skies/layers";

// @ts-expect-error A misspelled control.
const misspelled = drivenBy(powr);
// @ts-expect-error A string is not a control.
const named = drivenBy("power", { order: "skies/far_power" });
// @ts-expect-error A string is not a control, in a layer function's props either.
const stringProp = cloudDeck({ clear: "clouds" });
// @ts-expect-error An unknown prop.
const unknownProp = cloudDeck({ clear: clouds, heigth: 300 });
// @ts-expect-error A missing prop.
const missingProp = cloudDeck({ height: 300 });
// @ts-expect-error An unknown layer field.
const unknownField = overheadLayer({ image: "skies/stars", height: 2000, texel: 23, distance: 5 });
// @ts-expect-error A layer missing its texel.
const missingField = overheadLayer({ image: "skies/stars", height: 2000 });
// @ts-expect-error `{ from, to }` moves a number, not texels.
const numberOnGlow = horizonLayer({ image: "skies/far_city", glow: drivenBy(power, { from: 0, to: 1 }) });
// @ts-expect-error A texel helper decides texels, not a speed.
const texelsOnSpeed = horizonLayer({ image: "skies/far_city", speed: drivenBy(power) });
// @ts-expect-error A streak goes on `glow` alone.
const visibleStreak = horizonLayer({ image: "skies/far_city", visible: streak(power, { order: "skies/bolt_a", width: 0.1 }) });
// @ts-expect-error No such transition.
const transition = drivenBy(power, { transition: "wipe" });
// @ts-expect-error A control has no such verb.
const verb = power.toggle();
// @ts-expect-error `play` takes a period.
const noPeriod = power.play({});

// And these must pass.
const unnamed = defineSkyLayer(({ clear }: { clear: SkyControl }) => overheadLayer({ image: "skies/clouds", height: 300, texel: 4.5, visible: drivenBy(clear) }));
const started = defineSkyControl({ start: 0.5 });
const picked: Pick<OverheadLayer, "speed"> = { speed: drivenBy(power, { from: 8, to: 60 }) };

export { misspelled, named, stringProp, unknownProp, missingProp, unknownField, missingField, numberOnGlow, texelsOnSpeed, visibleStreak, transition, verb, noPeriod, unnamed, started, picked };
