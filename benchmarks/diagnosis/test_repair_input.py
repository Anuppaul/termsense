"""Offline checks for supplied recovery choices and read-only TAR inspection."""
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest

BINARY = Path(os.environ.get("TERMSENSE_TEST_BINARY", "target/release/termsense")).resolve()


@unittest.skipUnless(BINARY.is_file(), "requires a built TermSense binary")
class RepairInputTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.env = dict(PATH="/usr/bin:/bin", LC_ALL="C", HOME=temp.name,
                        TZ="UTC", TERMSENSE_RESEARCH_OFFLINE="1")

    def invoke(self, argv, data=""):
        return subprocess.run(argv, cwd=self.root, env=self.env, input=data, text=True,
                              capture_output=True, check=False, timeout=10)

    def diagnose(self, argv, code, text, fields=(), scoped=False, reject=False):
        flags = ["--observe-root", str(self.root)] if scoped else []
        for field in fields:
            flags.extend(["--repair-input", field])
        result = self.invoke([BINARY, "dynamic-diagnose", "--status", str(code),
                              *flags, "--", *argv], text)
        if reject:
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertEqual(result.stdout, "")
            return
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertFalse(report["network_used"] or report["repair_executed"])
        return report

    def test_reviewed_choices_and_independent_commands(self):
        (self.root / "sample").write_text("12345")
        (self.root / "other").write_text("12345")
        samples = [
            (["tr", "a", ""], ["replacement=z"], ["tr", "a", "z"], "zbc\n"),
            (["find", ".", "-maxdepth", "many"], ["depth=0"], ["find", ".", "-maxdepth", "0"], ".\n"),
            (["find", ".", "-type", "q"], ["type=l"], ["find", ".", "-type", "l"], ""),
            (["diff", "-U", "many", "other", "sample"], ["context=4"],
             ["diff", "-U", "4", "other", "sample"], ""),
            (["stat", "--printf"], ["file=sample", "field=size"], ["stat", "--printf=%s", "sample"], "5"),
            (["date", "-d", "2028-02-31"], ["date=2028-02-29"],
             ["date", "-d", "2028-02-29"], "Tue Feb 29 00:00:00 UTC 2028\n"),
        ]
        for original, inputs, fixed, expected in samples:
            with self.subTest(original=original):
                native = self.invoke(original)
                self.assertGreater(native.returncode, 0)
                plain = self.diagnose(original, native.returncode, native.stderr)
                info = plain["repair_reasoning"]["recovery"]
                self.assertFalse(info["operator_supplied"])
                self.assertEqual(set(info["repair_input_keys"]), {v.split("=")[0] for v in inputs})
                self.assertIsNone(plain["manual_action"])
                report = self.diagnose(original, native.returncode, native.stderr, inputs)
                self.assertTrue(report["repair_reasoning"]["recovery"]["operator_supplied"])
                self.assertEqual(report["decision"]["recommend"]["argv"], fixed[1:])
                self.assertEqual(report["manual_action"]["argv"], fixed)
                # Only the independent test command can run.
                checked = self.invoke(fixed, "abc\n")
                self.assertEqual((checked.returncode, checked.stdout, checked.stderr), (0, expected, ""))

    def test_invalid_values_cannot_override_evidence(self):
        for argv, bad in [
            (["find", ".", "-type", "q"], ["type=-delete", "type=x", "type=f;id", "depth=0"]),
            (["find", ".", "-maxdepth", "many"], ["depth=-1", "depth=3.1", "depth=4294967296"]),
            (["date", "-d", "2026-13-17"], ["date=1900-02-29", "date=2026-02-29", "date=2028-04-31"]),
            (["tr", "a", ""], ["replacement=", "replacement=ab", "replacement=\\1"]),
        ]:
            native = self.invoke(argv)
            for field in bad:
                with self.subTest(field=field):
                    self.diagnose(argv, native.returncode, native.stderr, [field], reject=True)
        argv = ["stat", "--printf"]
        text = self.invoke(argv).stderr
        for fields in (["file=name"], ["file=a", "file=b"], ["field=size", "file=../x"],
                       ["file=--help", "field=name"], ["file=data", "field=%n"]):
            self.diagnose(argv, 1, text, fields, reject=True)
        for code, message in ((0, text), (130, text), (1, text + "unexpected\n")):
            self.diagnose(argv, code, message, ["file=a", "field=size"], reject=True)
        self.diagnose(["ln", "source", "old"], 1, "ln: failed to create hard link 'old': File exists",
                      ["file=new"], reject=True)
        self.diagnose(["find", ".", "-type", "z", "-delete"], 1,
                      "find: Unknown argument to -type: z", ["type=f"], reject=True)
        conflict = self.invoke([BINARY, "dynamic-diagnose", "--status", "1", "--official",
                                "--repair-input", "depth=2", "--", "find", ".", "-maxdepth", "many"])
        self.assertEqual(conflict.returncode, 2)

    def test_bound_budget_and_certificate_path(self):
        args = ["xz", "--memlimit-decompress=2MiB", "-t", "stream.xz"]
        text = "xz: stream.xz: Memory usage limit reached\nxz: 7 MiB of memory is required. The limit is 2 MiB."
        for field in ("memory-mib=2", "memory-mib=6", "memory-mib=0", "memory-mib=unlimited"):
            self.diagnose(args, 1, text, [field], reject=True)
        report = self.diagnose(args, 1, text, ["memory-mib=12"])
        self.assertEqual(report["manual_action"]["argv"][1], "--memlimit-decompress=12MiB")
        args = ["openssl", "x509", "-in", "broken.pem", "-noout"]
        report = self.diagnose(args, 1, "Could not find certificate from broken.pem",
                               ["certificate=published.pem"])
        self.assertEqual(report["manual_action"]["argv"], ["openssl", "x509", "-in", "published.pem", "-noout"])
        self.diagnose(["openssl", "verify", "-CAfile", "old.pem", "site.pem"], 1,
                      "Error loading file old.pem", ["certificate=site.pem"], reject=True)

    @unittest.skipUnless(shutil.which("jq"), "requires jq")
    def test_public_string_is_a_value_not_filter_code(self):
        args = ["jq", "$label", "input.json"]
        text = "jq: error: $label is not defined at <top-level>, line 1:\n$label\njq: 1 compile error\n"
        report = self.diagnose(args, 3, text, ["string=demo"])
        self.assertEqual(report["manual_action"]["argv"], ["jq", "--arg", "label", "demo", "$label", "input.json"])
        self.diagnose(args, 3, text, ["string=demo|env"], reject=True)
        self.diagnose([*args, "--from-file", "x"], 3, text, ["string=demo"], reject=True)

    def archive(self, names, fmt=tarfile.USTAR_FORMAT, override=None, link=False):
        path = self.root / "input.tar"
        with tarfile.open(path, "w", format=fmt) as stream:
            for name in names:
                info = tarfile.TarInfo(name)
                info.mtime = 100.25 if fmt == tarfile.PAX_FORMAT else 100
                if override:
                    info.pax_headers["path"] = override
                if link:
                    info.type = tarfile.SYMTYPE
                    info.linkname = "elsewhere"
                else:
                    info.size = 3
                stream.addfile(info, io.BytesIO(b"123"))
        return path

    def test_single_member_and_ambiguous_or_untrusted_archives(self):
        args = ["tar", "-tf", "input.tar", "absent"]
        for fmt in (tarfile.USTAR_FORMAT, tarfile.PAX_FORMAT):
            path = self.archive(["docs/one file.txt"], fmt)
            before = path.read_bytes()
            failure = self.invoke(args)
            self.assertEqual(failure.returncode, 2)
            msg = failure.stderr
            self.assertIsNone(self.diagnose(args, 2, msg)["manual_action"])
            report = self.diagnose(args, 2, msg, scoped=True)
            fixed = ["tar", "-tf", "input.tar", "docs/one file.txt"]
            self.assertEqual(report["manual_action"]["argv"], fixed)
            self.assertEqual(self.invoke(fixed).stdout, "docs/one file.txt\n")
            self.assertEqual(path.read_bytes(), before)
            self.assertFalse((self.root / "docs").exists())
        for names in (["a", "b"], ["../escape"], ["--option"], ["absent"]):
            self.archive(names)
            self.assertIsNone(self.diagnose(args, 2, msg, scoped=True)["manual_action"])
        self.archive(["a"], tarfile.PAX_FORMAT, override="different")
        self.assertIsNone(self.diagnose(args, 2, msg, scoped=True)["manual_action"])
        self.archive(["a"], link=True)
        self.assertIsNone(self.diagnose(args, 2, msg, scoped=True)["manual_action"])
        raw = self.archive(["one"]).read_bytes()
        for content in (raw[:1024], b"x" + raw[1:], raw + bytes(10240), raw + b"x"):
            path.write_bytes(content)
            self.assertIsNone(self.diagnose(args, 2, msg, scoped=True)["manual_action"])
        self.archive(["one", "two"])
        report = self.diagnose(args, 2, msg, ["member=two"], scoped=True)
        self.assertEqual(report["manual_action"]["argv"][-1], "two")
        self.diagnose(args, 2, msg, ["member=../bad"], scoped=True, reject=True)
