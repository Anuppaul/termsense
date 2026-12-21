"""Offline result checks with independently specified commands and stdout."""
import json
import lzma
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

BINARY = Path(os.environ.get("TERMSENSE_TEST_BINARY", "target/release/termsense")).resolve()
SAMPLES = (
    ("cut", ["-c", "5-2"], ["-c", "2-5"], "abcdef\n", "bcde\n"),
    ("cut", ["--fields", "0"], ["--fields", "1"], "one\ttwo\n", "one\n"),
    ("sort", ["-t", "||"], ["-t", "|"], "b|0\na|2\n", "a|2\nb|0\n"),
    ("tr", ["m-j", "J-M"], ["j-m", "J-M"], "jkmn\n", "JKMn\n"),
    ("grep", ["-E", "[pq"], ["-E", "[pq]"], "pa\nab\nq\n", "pa\nq\n"),
    ("grep", ["-F", "-E", "cat"], ["-F", "cat"], "cat\ndog\n", "cat\n"),
    ("sed", ["0p"], ["1p"], "first\nlast\n", "first\nfirst\nlast\n"),
    ("sed", ["-e", "s#red#blue"], ["-e", "s#red#blue#"], "red red\n", "blue red\n"),
)


@unittest.skipUnless(BINARY.is_file(), "requires a built TermSense binary")
class NativeRepairTests(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.home = home.name

    def invoke(self, argv, data):
        env = dict(HOME=self.home, PATH="/usr/bin:/bin", LC_ALL="C", TERMSENSE_RESEARCH_OFFLINE="1")
        return subprocess.run(argv, input=data, capture_output=True, text=True, env=env,
                              cwd=self.home, timeout=8, check=False)

    def report(self, args, data):
        result = self.invoke([BINARY, *args], data)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertFalse(report["network_used"] or report["repair_executed"])
        return report

    def test_real_parser_failures_and_independent_output(self):
        for program, bad, fixed, data, expected in SAMPLES:
            with self.subTest(program=program, args=bad):
                failed = self.invoke([program, *bad], data)
                self.assertGreater(failed.returncode, 0)
                args = ["dynamic-diagnose", "--status", str(failed.returncode), "--", program, *bad]
                report = self.report(args, failed.stderr)
                self.assertEqual(report["decision"]["recommend"]["argv"], fixed)
                self.assertEqual(report["manual_action"]["argv"], [program, *fixed])
                self.assertTrue(report["repair_reasoning"]["post_repair_verification"])
                self.assertIsNone(report["repair_reasoning"]["abstention"])
                # Run only our independently declared command, never engine output.
                result = self.invoke([program, *fixed], data)
                self.assertEqual((result.returncode, result.stdout, result.stderr), (0, expected, ""))
                sample = dict(program=program,
                              before=dict(status=failed.returncode, stderr=failed.stderr, complete=True),
                              after=dict(status=0, stderr=result.stderr, complete=True),
                              output_check=dict(expected_stdout=expected, observed_stdout=result.stdout))
                verified = self.report(["verify-outcome"], json.dumps(sample))
                self.assertTrue(verified["output_match"])
                self.assertFalse(verified["repair_verified"] or verified["command_executed"])

    def test_scoped_file_edits_require_current_evidence(self):
        path = Path(self.home) / "sample"
        for program, args, fixed, content in (
            ("stat", ["sample/"], ["sample"], b"plain"),
            ("xz", ["--format=lzma", "--test", "sample"],
             ["--format=xz", "--test", "sample"], lzma.compress(b"known data")),
        ):
            with self.subTest(program=program):
                path.write_bytes(content)
                failure = self.invoke([program, *args], "")
                self.assertEqual(failure.returncode, 1)
                prefix = ["dynamic-diagnose", "--status", "1"]
                command = ["--", program, *args]
                scoped = [*prefix, "--observe-root", self.home, *command]
                self.assertIsNone(self.report([*prefix, *command], failure.stderr)["manual_action"])
                report = self.report(scoped, failure.stderr)
                self.assertEqual(report["manual_action"]["argv"], [program, *fixed])
                self.assertEqual(self.invoke([program, *fixed], "").returncode, 0)
                self.assertEqual(path.read_bytes(), content)
                self.assertIsNone(self.report(scoped, failure.stderr + "another error\n")["manual_action"])
                path.unlink()
                self.assertIsNone(self.report(scoped, failure.stderr)["manual_action"])
                target = path.with_name("original")
                target.write_bytes(content)
                path.symlink_to(target)
                self.assertIsNone(self.report(scoped, failure.stderr)["manual_action"])
                path.unlink()
                target.unlink()
                if program == "xz":
                    path.write_bytes(b"not compressed" * 9)
                    self.assertIsNone(self.report(scoped, failure.stderr)["manual_action"])
                    path.unlink()

    def test_success_does_not_prove_output_or_repair(self):
        sample = dict(program="cut", before=dict(status=1, stderr="cut: invalid decreasing range", complete=True),
                      after=dict(status=0, stderr="", complete=True))
        original = self.report(["verify-outcome"], json.dumps(sample))
        self.assertNotIn("output_match", original)
        self.assertEqual(original["outcome"], "successful_exit_observed_not_repair_proof")
        sample["output_check"] = dict(expected_stdout="ok\n", observed_stdout="ok")
        mismatch = self.report(["verify-outcome"], json.dumps(sample))
        self.assertIs(mismatch["output_match"], False)
        self.assertEqual(mismatch["outcome"], "successful_exit_output_mismatch")
        sample["after"]["complete"] = False
        self.assertNotIn("output_match", self.report(["verify-outcome"], json.dumps(sample)))
        sample["after"].update(complete=True, status=1, stderr=sample["before"]["stderr"])
        self.assertNotIn("output_match", self.report(["verify-outcome"], json.dumps(sample)))
        sample["output_check"]["observed_stdout"] = "a" * 65537
        self.assertNotEqual(self.invoke([BINARY, "verify-outcome"], json.dumps(sample)).returncode, 0)

    def test_terminal_preserves_failure_and_quotes_character_sets(self):
        result = self.invoke([BINARY, "run", "--", "grep", "-E", "[pq"], "pa\n")
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, "")
        self.assertIn("grep -E '[pq]'", result.stderr)
        self.assertIn("Verify after repair", result.stderr)
        self.assertEqual(result.stderr.count("The pattern contains an incomplete bracket expression."), 1)
