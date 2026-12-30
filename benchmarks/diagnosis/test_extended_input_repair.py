"""Fresh native read-only tool failures; independent fixed invocations."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

BIN = Path(os.environ.get("TERMSENSE_TEST_BINARY", Path(__file__).resolve().parents[2] / "target/release/termsense"))
CASES = [
    ("base64", ["ledger.txt"], [], b"record\n"),
    ("base32", ["ledger.txt"], ["-w", "20"], b"record\n"),
    ("fmt", ["ledger.txt"], ["-w", "40"], b"a short paragraph\n"),
    ("tsort", ["ledger.txt"], [], b"a b\nb c\n"),
    ("stat", ["ledger.txt"], ["--format", "%s"], b"data\n"),
    ("sort", ["ledger.txt"], ["-n"], b"2\n1\n"),
    ("comm", ["ledger.txt", "other.txt"], ["-3"], b"a\nb\n"),
    ("join", ["ledger.txt", "other.txt"], ["-1", "1"], b"a 1\nb 2\n"),
]


@unittest.skipUnless(BIN.is_file(), "compiled executable unavailable")
class ExtendedReadOnlyInputs(unittest.TestCase):
    def report(self, root, env, command, native):
        process = subprocess.run([BIN, "dynamic-diagnose", "--observe-root", root,
                                  "--status", str(native.returncode), "--", *command],
                                 input=native.stderr, capture_output=True, cwd=root,
                                 env=env, timeout=6, check=True)
        result = json.loads(process.stdout)
        self.assertFalse(result["repair_executed"])
        self.assertFalse(result["network_used"])
        return result

    def test_native_failure_and_independent_manual_corrections(self):
        for tool, files, flags, contents in CASES:
            with self.subTest(tool=tool), tempfile.TemporaryDirectory() as root:
                env = dict(HOME=root, PATH="/usr/bin:/bin", LC_ALL="C", TERMSENSE_RESEARCH_OFFLINE="1")
                home = Path(root)
                (home / files[0]).write_bytes(contents)
                if len(files) > 1:
                    (home / files[1]).write_text("a 3\nb 4\n" if tool == "join" else "a\nc\n")
                wrong = [tool, *flags, "ledgre.txt", *files[1:]]
                native = subprocess.run(wrong, cwd=root, env=env, capture_output=True, timeout=3)
                self.assertNotEqual(native.returncode, 0)
                result = self.report(root, env, wrong, native)
                action = result.get("repair_reasoning", {}).get("manual_repair")
                self.assertEqual(action["kind"] if action else None, "use_existing_input", result)
                self.assertEqual(action["argument_index"], len(flags))
                self.assertEqual(action["replacement"], files[0])
                self.assertFalse((home / "ledgre.txt").exists())
                self.assertEqual((home / files[0]).read_bytes(), contents)
                # The verifier only executes this predeclared argv, not model output.
                fixed = subprocess.run([tool, *flags, *files], cwd=root, env=env,
                                       capture_output=True, timeout=3, check=True)
                self.assertEqual(fixed.returncode, 0)
                print("EXTENDED", tool, native.returncode, "->", fixed.returncode, flush=True)

    def test_ambiguous_alternatives_abstain(self):
        with tempfile.TemporaryDirectory() as root:
            env = dict(HOME=root, PATH="/usr/bin:/bin", LC_ALL="C", TERMSENSE_RESEARCH_OFFLINE="1")
            for name in ("ledger.txt", "ledgrs.txt"):
                (Path(root) / name).write_text("data\n")
            command = ["base64", "ledgr.txt"]
            native = subprocess.run(command, cwd=root, env=env, capture_output=True, timeout=3)
            self.assertNotEqual(native.returncode, 0)
            report = self.report(root, env, command, native)
            self.assertIsNone(report.get("repair_reasoning", {}).get("manual_repair"))
