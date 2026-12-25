"""The committed scripted-run fixtures are what their generator writes."""

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from PIL import Image

REPO = Path(__file__).resolve().parents[2]
GENERATOR = REPO / "tools" / "gen_scripted_run_fixtures.py"
COMMITTED = REPO / "content" / "dev"
FIXTURES = ("maps/scripted-run-*.map", "models/scripted-run/*", "textures/scripted-run/*", "textures/scripted_run_*/*")


def fixtures(content):
    return {path.relative_to(content) for pattern in FIXTURES for path in content.glob(pattern)}


def pixels(path):
    with Image.open(path) as image:
        return image.mode, image.size, image.tobytes()


class ScriptedRunFixtures(unittest.TestCase):
    def test_a_fresh_run_reproduces_the_committed_files(self):
        with tempfile.TemporaryDirectory() as folder:
            fresh = Path(folder)
            subprocess.run([sys.executable, GENERATOR, "--out", fresh], check=True)
            self.assertEqual(fixtures(fresh), fixtures(COMMITTED))
            for name in fixtures(fresh):
                # PNG bytes may differ between zlib builds.
                read = pixels if name.suffix == ".png" else Path.read_bytes
                with self.subTest(name=str(name)):
                    self.assertTrue(read(fresh / name) == read(COMMITTED / name), "stale or edited by hand")


if __name__ == "__main__":
    unittest.main()
