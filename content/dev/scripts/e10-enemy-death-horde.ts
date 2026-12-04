// Life-state entry counts for runtime waves and a progress gate for placed story enemies.
// Luau twin: e10-enemy-death-horde.luau.
import { defineReaction, entersLifeState, fire, getMapEntities, npcs, read, update, updateState, wait } from "postretro";
import { enemyDeath, progression } from "./combat-lifecycle";
import { corrosive } from "./damage-types";
import { HORDE_HEALTH, waves } from "./e10-enemy-death-wave-state";

const wave = npcs({ tag: "e10-wave" });
const countKill = defineReaction("waves.countKill", updateState(waves.kills, read(waves.kills).plus(1)));
const reset = defineReaction("levelLoad", updateState(waves.kills, 0));

const waveDeath = enemyDeath.override({ tag: "e10-wave" }, (impact) => {
  const { target, source } = impact;
  const alreadyDead = target.inLifeState("dead");
  const killed = target.healthBefore.gt(0).and(target.healthAfter.le(0)).and(alreadyDead.not());
  // The benchmark deals corrosive damage to the entire wave group. Earlier
  // wave corpses keep their pose through that repeated scripted hit.
  const gibbed = target.healthAfter.le(-3).and(alreadyDead.and(impact.type(corrosive)).not());
  return [
    { when: killed.and(gibbed.not()), do: [target.playAnim("death")] },
    { when: killed, do: [target.setLifeState("dead"), update(progression.xp.byPlayer(source), (xp) => xp.plus(10))] },
    { when: gibbed, do: [target.setLifeState("dead"), target.despawn()] },
  ];
});

export function setupLevel() {
  const waveSpawns = getMapEntities("spawner", { tag: "e10-wave-spawner" }).flatMap((s) => s.fire());
  const storySpawns = getMapEntities("spawner", { tag: "e10-story-spawner" }).flatMap((s) => s.fire());
  const spawnWave = defineReaction("e10.spawnWave", { sequence: waveSpawns });
  const benchmarkWave = defineReaction("e10.benchmarkWave", [
    ...waveSpawns,
    wait(1_000),
    wave.damage(HORDE_HEALTH, { type: corrosive }),
  ]);
  const spawnStory = defineReaction("e10.spawnStory", { sequence: storySpawns });
  const storyClear = defineReaction("e10.storyClear", {
    progress: { tag: "e10-story-placed", at: 1, fire: "e10.spawnStory" },
  });
  const reactions = [reset, countKill, spawnWave, benchmarkWave, spawnStory, storyClear];
  if (getMapEntities("spawner", { tag: "e10-benchmark-auto" }).length > 0) {
    // Opt in from a benchmark copy of the map. Playback suspends player input.
    const cadence = Array.from({ length: 32 }, () => [wait(2_000), ...fire(benchmarkWave)]).flat();
    reactions.push(defineReaction("levelLoad", cadence));
  }
  return {
    events: [waveDeath],
    reactions,
    npcEvents: [wave.on(entersLifeState("dead"), [countKill])],
  };
}
