"""End-to-end command lookup with synthetic executables that must never run."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

BIN = Path(os.environ.get("TERMSENSE_TEST_BINARY", "target/release/termsense")).resolve()


@unittest.skipUnless(BIN.is_file(), "requires a built TermSense binary")
class CommandLookup(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = dict(PATH=tmp.name, HOME=tmp.name, LC_ALL="C", TERMSENSE_RESEARCH_OFFLINE="1")

    def add(self, tool):
        path = self.root / tool
        path.write_text("#!/bin/sh\n: > executed\n")
        path.chmod(0o755)
        return path

    def invoke(self, *args, data=""):
        result = subprocess.run([BIN, *args], text=True, input=data, capture_output=True,
                                cwd=self.root, env=self.env, timeout=5)
        self.assertFalse((self.root / "executed").exists())
        return result

    def lookup(self, *words):
        result = self.invoke("fix", "--json", "--", *words)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertFalse(report["network_used"] or report["repair_executed"])
        return report

    def test_nvidia_with_and_without_driver_tools(self):
        for installed in (False, True):
            if installed:
                self.add("nvidia-smi")
            for words in [("NVIDIA", "SMI"), ("nvidia", "smi"), ("nvidia_smi",),
                          ("nvidiasmi",), ("NVIDIA-SMI",), ("nvidia", "-smi")]:
                report = self.lookup(*words)
                self.assertEqual(report["candidate"], "nvidia-smi")
                self.assertEqual(report["installed"], installed)
                self.assertEqual(report["query"], "nvidia-smi command not found Linux")
                failed = self.invoke("run", "--", *words)
                self.assertEqual(failed.returncode, 127)
                self.assertEqual(failed.stdout, "")
                self.assertIn("nvidia-smi", failed.stderr)
                self.assertEqual(failed.stderr.count("TermSense:"), 1)
                self.assertNotIn("Searching the web", failed.stderr)
                if not installed:
                    self.assertIn("command -v", failed.stderr)
                    self.assertIn("not found on PATH", failed.stderr)
        output = self.invoke("run", "--", "NVIDIA", "SMI", "-L").stderr
        self.assertIn("nvidia-smi -L", output)
        self.assertIn("hyphen", output)

    def test_dynamic_path_candidates_and_ambiguity(self):
        for name, words in [
            ("tundra-metrics", ("tundra", "metrics")),
            ("frost_node", ("Frost", "Node")),
            ("juniperctl", ("juniper", "ctl")),
            ("nova-data-view", ("nova", "data", "view")),
            ("acme.monitor", ("acme", "monitor")),
        ]:
            self.add(name)
            result = self.lookup(*words)
            self.assertEqual(result["candidate"], name)
            self.assertIsNone(result["query"])
            self.assertTrue(result["installed"])
        self.assertEqual(self.lookup("TUNDRA_METRICS")["candidate"], "tundra-metrics")
        self.assertEqual(self.lookup("tundra-mterics")["candidate"], "tundra-metrics")
        self.add("tundra_metrics")
        self.assertIsNone(self.lookup("tundra", "metrics")["candidate"])
        self.add("acme")
        self.assertIsNone(self.lookup("acme", "monitor")["candidate"])
        self.add("broken-name").chmod(0o644)
        self.assertIsNone(self.lookup("broken", "name")["candidate"])

    def test_does_not_export_private_text_or_replay_unknown_flags(self):
        self.add("nvidia-smi")
        for arg in ("--token=PRIVATE", "test;echo PRIVATE", "PRIVATE\nreset", "--gpu-reset"):
            report = self.lookup("nvidia", "smi", arg)
            self.assertNotIn(arg, json.dumps(report))
            self.assertNotIn(arg, self.invoke("run", "--", "nvidia", "smi", arg).stderr)
            self.assertTrue(report["omitted_arguments"])
        for words in (("./nvidia", "smi"), ("nvidia", "smi;id"), ("private-company", "secret"),
                      ("nvidia", "smi/other"), ("nvidia", ""), ("nvidia", "smi\n")):
            report = self.lookup(*words)
            self.assertIsNone(report["query"])
            self.assertIsNone(report["candidate"])

    def test_unknown_public_search_is_bounded_and_interactive_only(self):
        for words in (("example", "--token=PRIVATE"), ("example", "/tmp/path"), ("x", "y"),
                      ("example", "tool", "more", "arguments")):
            output = self.invoke("fix", "--search", "--", *words).stderr
            self.assertIn("without arguments", output)
            self.assertNotIn("Searching the web", output)
            self.assertNotIn("PRIVATE", output)
        output = self.invoke("fix", "--search", "--", "example", "tool").stderr
        self.assertIn("no search evidence", output)
        self.assertNotIn("Searching the web", output)

    def test_status_and_evidence_must_match(self):
        for status, text, expected in [(127, "bash: nvidia: command not found", True),
                                       (127, "bash: other: command not found", False),
                                       (127, "bash: nvidia: command not found\nother failure", False),
                                       (127, "", False), (1, "bash: nvidia: command not found", False)]:
            result = self.invoke("dynamic-diagnose", "--status", str(status),
                                 "--", "nvidia", "smi", data=text)
            self.assertEqual(result.returncode, 0, result.stderr)
            report = json.loads(result.stdout)
            self.assertEqual(bool(report.get("command_lookup")), expected)
            if expected:
                self.assertEqual(report["command_lookup"]["candidate"], "nvidia-smi")

    def test_found_command_and_bad_interpreter_are_not_spelling_errors(self):
        self.add("nvidia-smi")
        self.add("nvidia").write_text("#!/missing-interpreter\n")
        result = self.invoke("run", "--", "nvidia", "smi")
        self.assertEqual(result.returncode, 127)
        self.assertNotIn("Suggested solution", result.stderr)
        self.assertIn("interpreter", result.stderr)
