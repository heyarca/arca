import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import bench_compare


class BenchmarkFixtureTests(unittest.TestCase):
    def test_benchmark_only_uses_explicit_reference(self):
        with tempfile.TemporaryDirectory() as home:
            directory = Path(home)
            (directory / "openai").mkdir()
            (directory / "openai/c1_yuan_lunch.json").write_text('{"text":"테스트"}')
            scribe = directory / "approved-transcript.json"
            scribe.write_text('{"words":[{"text":"테스트","start":2640,"end":2641}]}')
            cmd = [sys.executable, str(Path(bench_compare.__file__).resolve()), "--data-dir", home]
            subprocess.run([*cmd, "turbo-filter"], env={}, capture_output=True, check=True)
            self.assertNotIn("openai_vs_scribe", json.loads((directory / "results.json").read_text())[0])
            subprocess.run([*cmd, "--scribe-source", str(scribe), "turbo-filter"], env={}, capture_output=True, check=True)
            self.assertEqual(json.loads((directory / "results.json").read_text())[0]["openai_vs_scribe"], 100.0)
