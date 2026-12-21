"""Exercise evidence binding and manual-only recovery outside the scoring fixtures."""
import gzip
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import zipfile

BINARY = Path(os.environ.get("TERMSENSE_TEST_BINARY", "target/release/termsense")).resolve()


@unittest.skipUnless(BINARY.is_file(), "requires a built TermSense binary")
class RecoveryTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.env = dict(HOME=temp.name, LC_ALL="C", PATH="/usr/bin:/bin",
                        TERMSENSE_RESEARCH_OFFLINE="1")

    def run_command(self, command, data=""):
        return subprocess.run(command, input=data, text=True, capture_output=True,
                              cwd=self.root, env=self.env, timeout=10)

    def inspect(self, argv, status, text, scoped=True):
        flags = ["--observe-root", self.root] if scoped else []
        command = [BINARY, "dynamic-diagnose", "--status", str(status), *flags, "--", *argv]
        result = self.run_command(command, text)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertFalse(report["network_used"] or report["repair_executed"])
        return report

    def test_parser_edits_against_known_output(self):
        for bad, fixed, data, expected in (
            (["cut", "-d", "|", "-c", "2"], ["cut", "-d", "|", "-f", "2"], "x|yy|z\n", "yy\n"),
            (["tr", "[:uppercase:]", "a-z"], ["tr", "[:upper:]", "a-z"], "AZxy1\n", "azxy1\n"),
            (["tr", "-d", "i", "o"], ["tr", "-d", "i"], "radio\n", "rado\n"),
            (["grep", "-E", r"ab\1"], ["grep", "-E", r"(ab)\1"], "ab\nabab\n", "abab\n"),
            (["sed", "qw"], ["sed", "q"], "first\nsecond\n", "first\n"),
        ):
            with self.subTest(argv=bad):
                native = self.run_command(bad, data)
                self.assertGreater(native.returncode, 0)
                report = self.inspect(bad, native.returncode, native.stderr, False)
                self.assertEqual(report["manual_action"]["argv"], fixed)
                self.assertEqual(report["decision"]["recommend"]["argv"], fixed[1:])
                # Only the independently declared invocation is executed.
                result = self.run_command(fixed, data)
                self.assertEqual((result.returncode, result.stdout, result.stderr), (0, expected, ""))
                wrapped = self.run_command([BINARY, "run", "--", *bad], data)
                self.assertEqual(wrapped.returncode, native.returncode)
                self.assertEqual(wrapped.stdout, native.stdout)
                self.assertIn("Suggested solution (manual)", wrapped.stderr)

    def test_missing_intent_and_writes_never_become_commands(self):
        samples = [
            (["tr", "r", ""], 1, "tr: when not truncating set1, string2 must be non-empty"),
            (["date", "-d", "2031-19-04"], 1, "date: invalid date '2031-19-04'"),
            (["dd", "if=src", "of=old", "conv=excl"], 1, "dd: failed to open 'old': File exists"),
            (["ln", "src", "old"], 1, "ln: failed to create hard link 'old': File exists"),
            (["patch", "--batch", "src", "edit.patch"], 2, "patch: **** Only garbage was found in the patch input."),
            (["openssl", "verify", "-CAfile", "roots.pem", "site.pem"], 1,
             "Error loading file roots.pem\nAA22:error:01:x509 certificate routines:read:no certificate found:source:3:"),
        ]
        (self.root / "old").write_text("keep")
        for argv, status, message in samples:
            with self.subTest(argv=argv):
                report = self.inspect(argv, status, message)
                self.assertIsNone(report["manual_action"])
                plan = report["repair_reasoning"]
                self.assertTrue(plan["recovery"]["required_input"])
                self.assertTrue(plan["post_repair_verification"])
                self.assertNotIn("recommend", report["decision"])
                wrong = self.inspect(argv, status, message + "\nother failure")
                self.assertFalse((wrong["repair_reasoning"] or {}).get("recovery"))
        self.assertEqual((self.root / "old").read_text(), "keep")

    def test_ambiguous_directory_hidden_file_and_symlink(self):
        folder = self.root / "logs"
        folder.mkdir()
        argv = ["cat", "logs"]
        message = "cat: logs: Is a directory"
        first = folder / "a log"
        first.write_text("first")
        self.assertIsNone(self.inspect(argv, 1, message, False)["manual_action"])
        self.assertEqual(self.inspect(argv, 1, message)["manual_action"]["argv"], ["cat", "logs/a log"])
        second = folder / "another"
        second.write_text("second")
        self.assertIsNone(self.inspect(argv, 1, message)["manual_action"])
        first.unlink()
        second.rename(folder / ".private")
        self.assertIsNone(self.inspect(argv, 1, message)["manual_action"])
        (folder / ".private").unlink()
        first.symlink_to("/dev/null")
        self.assertIsNone(self.inspect(argv, 1, message)["manual_action"])

    @unittest.skipUnless(shutil.which("unzip"), "needs Info-ZIP")
    def test_silent_zip_status_and_conflicting_evidence(self):
        with zipfile.ZipFile(self.root / "bundle.zip", "w") as archive:
            archive.writestr("sub/readme.txt", "one")
        argv = ["unzip", "-t", "bundle.zip", "old"]
        self.assertIsNone(self.inspect(argv, 11, "", False)["manual_action"])
        report = self.inspect(argv, 11, "")
        self.assertEqual(report["manual_action"]["argv"][-1], "sub/readme.txt")
        for code, message in [(0, ""), (130, ""), (11, "additional message")]:
            self.assertIsNone(self.inspect(argv, code, message)["manual_action"])
        with zipfile.ZipFile(self.root / "bundle.zip", "a") as archive:
            archive.writestr("sub/other.txt", "two")
        self.assertIsNone(self.inspect(argv, 11, "")["manual_action"])
        (self.root / "bundle.zip").write_bytes(b"PK\\x03" * 30)
        self.assertIsNone(self.inspect(argv, 11, "")["manual_action"])

    def test_archive_candidates_must_be_one_stream(self):
        archive = gzip.compress(b"sample data for a bounded integrity check" * 4, mtime=0)
        longer = self.root / "full.gz"
        shorter = self.root / "partial.gz"
        longer.write_bytes(archive)
        shorter.write_bytes(archive[:-9])
        args = ["gzip", "-t", "requested.gz"]
        error = "gzip: requested.gz: No such file or directory"
        self.assertIsNone(self.inspect(args, 1, error, False)["manual_action"])
        report = self.inspect(args, 1, error)
        self.assertEqual(report["manual_action"]["argv"], ["gzip", "-t", "full.gz"])
        self.assertEqual(self.run_command(["gzip", "-t", "full.gz"]).returncode, 0)
        self.assertEqual(shorter.read_bytes(), archive[:-9])
        for data in (archive, archive[:-10] + b"!", gzip.compress(b"other"), archive + b"x" * 512):
            shorter.write_bytes(data)
            self.assertIsNone(self.inspect(args, 1, error)["manual_action"])
        shorter.unlink()
        shorter.symlink_to(longer)
        self.assertIsNone(self.inspect(args, 1, error)["manual_action"])

    def test_missing_path_roles_require_a_supported_observation(self):
        for argv, category in ((["cat", "notes"], "missing_file"),
                               (["sort", "-o", "sub/out", "notes"], "missing_directory")):
            with self.subTest(argv=argv):
                (self.root / "notes").unlink(missing_ok=True)
                if argv[0] == "sort":
                    (self.root / "notes").write_text("a\n")
                failure = self.run_command(argv)
                self.assertGreater(failure.returncode, 0)
                local = self.inspect(argv, failure.returncode, failure.stderr)
                self.assertEqual(local["repair_reasoning"]["category"], category)
                plain = self.inspect(argv, failure.returncode, failure.stderr, False)
                self.assertEqual(plain["repair_reasoning"]["category"], "missing_resource")

    def test_conflicting_or_unrelated_argument_evidence(self):
        for args, status, text in (
            (["tr", "-d", "ab", "xy"], 1, "tr: extra operand 'zz'"),
            (["grep", "-E", r".*\1"], 2, "grep: Invalid back reference"),
            (["cut", "-d", ":", "-b", "5", "-x"], 1,
             "cut: an input delimiter may be specified only when operating on fields"),
            (["sed", "-i", "Qw", "log"], 1, "sed: -e expression #1, char 2: extra characters after command"),
            (["gzip", "-t", "input.gz"], 1, "gzip: other.gz: not in gzip format"),
        ):
            with self.subTest(args=args):
                report = self.inspect(args, status, text)
                self.assertIsNone(report["manual_action"])
                self.assertFalse((report["repair_reasoning"] or {}).get("recovery"))
