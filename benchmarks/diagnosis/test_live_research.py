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
        args = [BIN, "search", "--json", "--approve", "python", "virtual", "environment"]
        def search():
            response = subprocess.run(args, env=self.env, text=True, capture_output=True,
                                      timeout=12, check=True)
            report = json.loads(response.stdout)
            self.assertFalse(report["repair_executed"])
            print("LIVE search", [(r["provider"], r["status"], len(r["results"]))
                                  for r in report["providers"]], flush=True)
            self.assertFalse(report["stopped_early"])
            return report["providers"][0]
        live = search()
        self.assertEqual(live["provider"], "mwmbl")
        if live["status"] in ("unavailable", "backoff"):
            self.skipTest("web index unavailable")
        self.assertEqual(live["status"], "live")
        if not live["results"]:
            self.skipTest("index returned no relevant links")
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
        self.assertIn("Conditional solution:", out)
        self.assertIn("Verify:", out)
        print("LIVE import failure with private identifier withheld and official source", flush=True)

    def test_documented_spelling_search(self):
        result = subprocess.run([BIN, "search", "--approve", "--json", "NVIDIA", "SMI"],
                                env=self.env, text=True, capture_output=True, timeout=12, check=True)
        data = json.loads(result.stdout)
        self.assertEqual(data["spelling"]["command"], "nvidia-smi")
        self.assertTrue(data["spelling"]["source"].startswith("https://docs.nvidia.com/"))
        self.assertTrue(data["stopped_early"])
        self.assertEqual(data["providers"], [])
        self.assertFalse((self.cache / "mwmbl.json").exists())
        print("LIVE reviewed search stopped at verified official spelling; no unrelated providers", flush=True)

    def test_command_failure_and_repair_verification(self):
        subprocess.run([BIN, "research-policy", "web"], env=self.env, check=True)
        code, out = shell_output("bash", f"{BIN} run -- python3 --versoin", offline=False, **self.env)
        self.assertEqual(code, 2, out)
        self.assertIn("python3 --version", out)
        self.assertNotIn("Searching the web", out)
        # This is a predeclared check. Never execute text extracted from a result.
        good = subprocess.run(["python3", "--version"], env=self.env, text=True,
                              capture_output=True, check=True, timeout=3)
        self.assertIn("Python 3", good.stdout)
        print("LIVE rejected option exit 2, independent python3 --version exit 0", flush=True)

    def test_real_missing_path(self):
        subprocess.run([BIN, "research-policy", "web"], env=self.env, check=True)
        code, out = shell_output("bash", f"{BIN} run -- ls /termsense-no-such-fixture-private",
                                 offline=False, **self.env)
        self.assertEqual(code, 2, out)
        self.assertIn("Searching the web", out)
        self.assertIn("Conditional solution:", out)
        self.assertIn("path_resolution.7.en.html", out)
        for path in self.cache.glob("*.json"):
            self.assertNotIn("termsense-no-such-fixture-private", path.read_text())
        print("LIVE missing file exit 2, checked path_resolution(7), private operand withheld", flush=True)

    def test_unfamiliar_native_options_and_dynamic_document(self):
        subprocess.run([BIN, "research-policy", "web"], env=self.env, check=True)
        grant = subprocess.run([BIN, "research-policy", "webpage-session",
                                "https://manpages.debian.org"], env=self.env,
                               text=True, capture_output=True, check=True).stdout.strip()
        self.env["TERMSENSE_RESEARCH_WEBPAGE_SESSION"] = grant
        for executable, typo, corrected, operands in [
            ("uname", "--kernle-name", "--kernel-name", []),
            ("wc", "--wrods", "--words", ["/dev/null"]),
        ]:
            failed = subprocess.run([executable, typo, *operands], env=self.env,
                                    text=True, capture_output=True, timeout=3)
            self.assertNotEqual(failed.returncode, 0)
            status, output = shell_output(
                "bash", f"{BIN} run -- {executable} {typo} " + " ".join(operands),
                offline=False, **self.env)
            self.assertEqual(status, failed.returncode, output)
            self.assertIn(corrected, output)
            good = subprocess.run([executable, corrected, *operands], env=self.env,
                                  capture_output=True, text=True, check=True, timeout=3)
            self.assertTrue(good.stdout.strip())
            print("LIVE unfamiliar rejection", executable, typo, status,
                  "independent fix", corrected, good.returncode, flush=True)
        # Read a newly discovered real public manual, rather than a catalog card.
        # Exercise the default budget, not a test-only override.
        data = subprocess.run([BIN, "command-knowledge", "wc", "--official"], env=self.env,
                              text=True, capture_output=True, timeout=12)
        self.assertEqual(data.returncode, 0, data.stderr)
        report = json.loads(data.stdout)["official_evidence"]
        self.assertTrue(report["network_attempted"])
        if not report["documents"]:
            # Independently inspect HTTP status, not the extracted solution.
            import urllib.request
            try:
                with urllib.request.urlopen("https://manpages.debian.org/bookworm/coreutils/wc.1.en.html",
                                            timeout=5) as page:
                    print("LIVE independent HTTP", page.status, page.geturl(), flush=True)
            except OSError as error:
                print("LIVE independent HTTP unavailable", str(error)[:120], flush=True)
        self.assertTrue(any("manpages.debian.org/bookworm/coreutils/wc.1.en.html" in doc["location"]
                            and doc["option_count"] > 0 for doc in report["documents"]), report)
        print("LIVE dynamic manual extraction", report["documents"], flush=True)


    def test_two_fresh_public_webpages(self):
        origins = ["https://docs.digitalocean.com", "https://docs.cpanel.net"]
        sources = [
            origins[0] + "/support/how-do-i-fix-disk-space-issues-on-my-droplet/",
            origins[1] + "/knowledge-base/general-server-administration/how-to-manage-your-hard-drive-space/",
        ]
        subprocess.run([BIN, "research-policy", "web"], env=self.env, check=True)
        grant = subprocess.run([BIN, "research-policy", "webpage-session", *origins],
                               env=self.env, text=True, capture_output=True, check=True)
        self.env["TERMSENSE_RESEARCH_WEBPAGE_SESSION"] = grant.stdout.strip()
        args = [BIN, "search", "--approve", "--json", "--source", sources[0],
                "--source", sources[1], "disk", "space"]
        result = subprocess.run(args, env=self.env, text=True, capture_output=True,
                                check=True, timeout=10)
        report = json.loads(result.stdout)
        self.assertFalse(report["repair_executed"])
        self.assertFalse(report["providers"], "Reviewed sources must not fan out to providers")
        print("LIVE two-source extraction", report["page_results"], flush=True)
        check = report["corroborated_check"]
        self.assertIsNotNone(check, report)
        self.assertEqual(check["check"], "df -h")
        self.assertEqual(set(check["sources"]), set(sources))
        independent = subprocess.run(["df", "-h"], env=self.env, capture_output=True,
                                     text=True, timeout=3, check=True)
        self.assertIn("Filesystem", independent.stdout)
        print("LIVE two independent source directives corroborated; independent df -h exit 0", flush=True)
        subprocess.run([BIN, "research-policy", "revoke"], env=self.env, check=True)
        revoked = subprocess.run(args, env=self.env, capture_output=True, text=True, timeout=3)
        self.assertNotEqual(revoked.returncode, 0)
        self.assertIn("blocked", revoked.stderr)

    def test_public_https_route_with_operator_confirmation(self):
        # A real public HTTP failure, not a local HTTP fixture or fabricated stderr.
        # The diagnosis itself is offline; only the two independently selected curl
        # invocations may access the public network.
        flags = ["curl", "--noproxy", "*", "--fail", "--silent", "--show-error", "--max-time", "20"]
        wrong = [*flags, "https://docs.python.org/3/termsense-nonexistent-page-2026.html"]
        expected = [*flags, "https://docs.python.org/3/library/venv.html"]
        failed = subprocess.run(wrong, env=self.env, capture_output=True, timeout=25)
        if failed.returncode != 22:
            self.skipTest(f"Public Python documentation not reachable as expected: curl {failed.returncode}")
        result = subprocess.run([BIN, "dynamic-diagnose", "--status", str(failed.returncode),
                                 "--repair-input", "route=/3/library/venv.html", "--", *wrong],
                                env=dict(self.env, TERMSENSE_RESEARCH_OFFLINE="1"),
                                input=failed.stderr, capture_output=True, timeout=10, check=True)
        receipt = json.loads(result.stdout)
        self.assertFalse(receipt["repair_executed"])
        self.assertFalse(receipt["network_used"])
        self.assertEqual(receipt["decision"]["recommend"]["argv"], expected[1:], receipt)
        verified = subprocess.run(expected, env=self.env, capture_output=True, timeout=25, check=True)
        self.assertIn(b"venv", verified.stdout)
        self.assertIn(b"virtual environment", verified.stdout)
        print("LIVE guided public HTTPS repair", failed.returncode, "->", verified.returncode, len(verified.stdout), "bytes", flush=True)
