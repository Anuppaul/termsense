"""Live public-source smoke tests. No user data, credentials or preloaded cache."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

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

    def test_index_round_trip(self):
        args = [BIN, "search", "--json", "--approve", "python", "venv"]
        def search():
            response = subprocess.run(args, env=self.env, text=True, capture_output=True,
                                      timeout=12, check=True)
            report = json.loads(response.stdout)
            self.assertFalse(report["repair_executed"])
            print("LIVE search", [(r["provider"], r["status"], len(r["results"]))
                                  for r in report["providers"]], flush=True)
            return report["providers"][0]
        live = search()
        self.assertEqual(live["provider"], "mwmbl")
        if live["status"] == "unavailable":
            self.skipTest("web index unavailable")
        self.assertEqual(live["status"], "live")
        self.assertTrue(live["results"])
        self.assertTrue(all(link.startswith("https://") for link in live["results"]))
        cached = search()
        self.assertEqual(cached["status"], "cache")
        self.assertEqual(cached["results"], live["results"])
        subprocess.run([BIN, "research-policy", "revoke"], env=self.env, check=True)
        blocked = subprocess.run(args, env=self.env, text=True, capture_output=True)
        self.assertNotEqual(blocked.returncode, 0)
        self.assertIn("blocked", blocked.stderr)

    def test_actual_import_failure(self):
        subprocess.run([BIN, "research-policy", "web"], env=self.env, check=True)
        code, out = shell_output("bash", f"{BIN} run -- python3 -c 'import termsense_private_absent'",
                                 offline=False, **self.env)
        self.assertEqual(code, 1)
        self.assertIn("ModuleNotFoundError", out)
        print("LIVE import diagnostics", out[-1350:], flush=True)
        self.assertIn("Searching the web", out)
        self.assertTrue((self.cache / "mwmbl.json").is_file())
        for path in self.cache.glob("*.json"):
            self.assertNotIn("termsense_private_absent", path.read_text())
        if "Official documentation:" not in out:
            self.skipTest("Python documentation unavailable")
        self.assertIn("https://docs.python.org/3/library/venv.html", out)
        print("LIVE import failure with private identifier withheld and official source", flush=True)
