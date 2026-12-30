"""Live public-source smoke tests. No user data, credentials or preloaded cache."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
from automatic_package_pty import shell_output

BIN = ROOT / "target/release/termsense"
ENABLED = (os.getenv("TERMSENSE_LIVE_TESTS") == "1" or
           (os.getenv("GITHUB_ACTIONS") == "true" and os.getenv("GITHUB_JOB") == "build"
            and os.getenv("GITHUB_REPOSITORY", "").lower() == "anuppaul/termsense"))


@unittest.skipUnless(ENABLED and not os.getenv("TERMSENSE_RESEARCH_OFFLINE"), "opt-in live tests")
class LiveResearch(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.env = dict(HOME=directory.name, XDG_CACHE_HOME=directory.name,
                        XDG_CONFIG_HOME=directory.name, PATH="/usr/bin:/bin", LC_ALL="C")
        self.cache = Path(directory.name) / "termsense-research-v1"
        self.assertFalse(self.cache.exists())

    def test_documentation(self):
        status, output = shell_output("bash", f"{BIN} run -- NVIDIA SMI", offline=False, **self.env)
        self.assertEqual(status, 127)
        self.assertIn("Suggested command: nvidia-smi", output)
        self.assertIn("Searching the web", output)
        for path in sorted(self.cache.glob("*.json")):
            entries = json.loads(path.read_text())["entries"]
            print("LIVE", path.stem, [(entry["query"], len((entry.get("report") or {}).get("results", [])))
                                      for entry in entries], flush=True)
        if "Official documentation:" not in output:
            self.skipTest("NVIDIA official site unavailable or incompatible response")
        self.assertIn("Documented executable: nvidia-smi", output)
        print("LIVE official spelling nvidia-smi verified with exit 127", flush=True)

    def test_community(self):
        result = subprocess.run([BIN, "research", "--provider", "stack-overflow",
                                 "--query", "ModuleNotFoundError", "--approve"],
                                env=self.env, text=True, capture_output=True, timeout=22)
        if result.returncode:
            print("LIVE Stack Exchange transport unavailable", result.stderr[:150], flush=True)
            self.skipTest("Stack Exchange transport unavailable")
        data = json.loads(result.stdout)
        self.assertTrue(data["network_used"])
        self.assertTrue(any("modulenotfounderror" in item["title"].lower()
                            for item in data["results"]))
        print("LIVE Stack Overflow results", len(data["results"]), flush=True)

    def test_web_index_schema(self):
        request = urllib.request.Request("https://api.mwmbl.org/api/v2/search/?q=python%20venv",
                                         headers={"User-Agent": "TermSense public search smoke test"})
        try:
            with urllib.request.urlopen(request, timeout=8) as response:
                data = json.loads(response.read(1048576))
        except (OSError, ValueError) as error:
            print("LIVE web index unavailable", str(error)[:100], flush=True)
            self.skipTest("Index unavailable")
        items = data["results"]
        print("LIVE web index count", len(items), "schema",
              {k: type(v).__name__ for k, v in items[0].items()} if items else {}, flush=True)
        self.assertIsInstance(items, list)
