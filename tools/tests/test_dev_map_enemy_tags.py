"""Guard the dev maps' enemy and revival policy tags.

The dev mod's `enemy-death` impact policy (content/dev/scripts/combat-lifecycle.ts)
supplies damage numbers, the death clip, and the transition to a corpse.
Spawner output takes its policy tags from `spawned_tags`. The two revival
policies need descriptors that take the dev mod's NPC life states.
"""

import re
import unittest
from pathlib import Path

DEV_MOD = Path(__file__).parents[2] / "content" / "dev"
MAPS = DEV_MOD / "maps"

# Descriptors carrying both `health` and `behavior`. Extend this when the dev
# mod registers a new enemy.
ENEMY_CLASSNAMES = {
    "reference_enemy",
    "limitator",
    "rifle_trooper",
    "rifle_warrior",
    "crossfire_raider",
    "crossfire_sentinel",
    "faction_sentiment_cabal",
    "faction_sentiment_resistance",
    "positional_sound_grunt",
    "pose_fixture_enemy",
    "stance_reference_enemy",
    "e10_horde_enemy",
    "drone_companion",
}
ENEMY_TAG = "enemy"
KVP = re.compile(r'^\s*"([^"]*)"\s+"([^"]*)"\s*$')
TOP_LEVEL_BINDING = re.compile(r"^(?:export )?(?:const|let|var|function) (\w+)", re.MULTILINE)
SET_HEALTH = re.compile(r"[.:]setHealth\s*\(\s*")
NONPOSITIVE_LITERAL = re.compile(r"(-?\d+(?:\.\d+)?)\s*[,)]")
CANONICAL_NAME = re.compile(r'\bcanonicalName\s*:\s*(?:"([^"]+)"|(\w+))')
STRING_BINDING = re.compile(r'^(?:export )?const (\w+)\s*=\s*"([^"]+)"', re.MULTILINE)
REVIVAL_POLICIES = {
    ("scripts/combat-lifecycle.ts", "combatDummyLifecycle"),
    ("scripts/combat-lifecycle.ts", "combatZombieLifecycle"),
}
REVIVAL_DESCRIPTORS = {
    "target_dummy": "scripts/target-dummy.ts",
    "coop_target_dummy": "scripts/coop-presentation-entities.ts",
    "reference_enemy": "scripts/reference-enemy.ts",
}


def entity_headers(text):
    """Yield each top-level entity's key/value pairs, skipping brushes and comments."""
    depth = 0
    header = None
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("//"):
            continue
        if stripped == "{":
            depth += 1
            if depth == 1:
                header = {}
            continue
        if stripped == "}":
            depth -= 1
            if depth == 0:
                yield header
            continue
        if depth == 1:
            match = KVP.match(line)
            if match:
                header[match.group(1)] = match.group(2)


def descriptor_entries(source):
    """Index dev descriptor source by its literal or constant canonical name."""
    constants = dict(STRING_BINDING.findall(source))
    descriptors = list(CANONICAL_NAME.finditer(source))
    for index, descriptor in enumerate(descriptors):
        end = descriptors[index + 1].start() if index + 1 < len(descriptors) else len(source)
        name = descriptor[1] or constants.get(descriptor[2])
        if name is not None:
            yield name, source[descriptor.end():end]


class DevMapEnemyTagTests(unittest.TestCase):
    def test_every_enemy_placement_and_spawner_carries_the_enemy_tag(self):
        maps = sorted(MAPS.glob("*.map"))
        self.assertTrue(maps, f"no maps found under {MAPS}")
        missing = []
        checked = 0
        for path in maps:
            for header in entity_headers(path.read_text(errors="replace")):
                classname = header.get("classname")
                if classname in ENEMY_CLASSNAMES:
                    key = "_tags"
                elif classname == "entity_spawner":
                    key = "spawned_tags"
                else:
                    continue
                checked += 1
                if ENEMY_TAG not in header.get(key, "").split():
                    origin = header.get("origin", "?")
                    missing.append(f"{path.name}: {classname} at {origin} lacks {key} `enemy`")
        self.assertGreater(checked, 0)
        self.assertEqual(missing, [])

    def test_only_the_dummy_and_combat_zombie_policies_can_set_positive_health(self):
        observed = set()
        for path in sorted(DEV_MOD.rglob("*")):
            if path.suffix not in {".ts", ".luau"}:
                continue
            text = path.read_text()
            bindings = list(TOP_LEVEL_BINDING.finditer(text))
            for call in SET_HEALTH.finditer(text):
                literal = NONPOSITIVE_LITERAL.match(text, call.end())
                if literal and float(literal[1]) <= 0:
                    continue
                binding = next((item for item in reversed(bindings) if item.start() < call.start()), None)
                relative_path = path.relative_to(DEV_MOD).as_posix()
                observed.add((relative_path, binding[1] if binding else ""))
        self.assertEqual(observed, REVIVAL_POLICIES)

    def test_every_revive_policy_target_has_the_mod_default_npc_life_states(self):
        manifest = (DEV_MOD / "start-script.ts").read_text()
        config = manifest.split("export default defineMod(", 1)[1]
        self.assertRegex(config, r"(?m)^  defaultNpcLifeStates,")
        for name, path in REVIVAL_DESCRIPTORS.items():
            source = (DEV_MOD / path).read_text()
            entries = dict(descriptor_entries(source))
            self.assertIn(name, entries, path)
            self.assertRegex(entries[name], r"\bbehavior\s*:", name)
            self.assertNotRegex(entries[name], r"\blifeStates\s*:", name)

        observed = set()
        for path in sorted(MAPS.glob("*.map")):
            for header in entity_headers(path.read_text(errors="replace")):
                classname = header.get("classname")
                if classname == "entity_spawner":
                    classname = header.get("archetype")
                    tags = header.get("spawned_tags", "").split()
                else:
                    tags = header.get("_tags", "").split()
                if "dummy" in tags or {"enemy", "combat-zombie"}.issubset(tags):
                    self.assertIn(classname, REVIVAL_DESCRIPTORS, f"{path.name}: {header}")
                    observed.add(classname)
        self.assertEqual(observed, set(REVIVAL_DESCRIPTORS))


if __name__ == "__main__":
    unittest.main()
