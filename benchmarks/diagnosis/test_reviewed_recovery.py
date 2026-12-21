"""Explicit operator choices are never execution authority."""
import os
import shutil
import unittest

import test_repair_input as support


@unittest.skipUnless(support.BINARY.is_file(), "requires a built TermSense binary")
class ReviewedRecovery(unittest.TestCase):
    setUp = support.RepairInputTests.setUp
    invoke = support.RepairInputTests.invoke
    diagnose = support.RepairInputTests.diagnose
    def test_no_implicit_writes(self):
        (self.root / "src").write_bytes(b"contents")
        (self.root / "old").write_bytes(b"preserve")
        (self.root / "checked").write_bytes(b"approved")
        (self.root / "alias").symlink_to("src")
        samples = [
            (["dd", "if=src", "of=old", "conv=excl"], 1, "dd: failed to open 'old': File exists",
             ["new-output=copy"], ["dd", "if=src", "of=copy", "conv=excl"]),
            (["dd", "if=src", "of=old", "bs=bad", "status=none"], 1, "dd: invalid number: 'bad'",
             ["new-output=copy", "bytes=1024"], ["dd", "if=src", "of=copy", "bs=1024", "conv=excl", "status=none"]),
            (["ln", "src", "old"], 1, "ln: failed to create hard link 'old': File exists",
             ["new-link=copy"], ["ln", "-T", "src", "copy"]),
            (["unzip", "src", "-d", "old"], 2, "checkdir:  cannot create extraction directory: old\n           File exists",
             ["new-directory=copy"], ["unzip", "-n", "src", "-d", "copy"]),
            (["sha256sum", "-c", "--strict", "old"], 1, "sha256sum: old: no properly formatted checksum lines found",
             ["trusted-manifest=checked"], ["sha256sum", "-c", "--strict", "checked"]),
            (["openssl", "verify", "-CAfile", "old", "src"], 1,
             "Error loading file old\nAA22:error:01:x509 certificate routines:read:no certificate found:source:3:",
             ["approved-ca=checked"], ["openssl", "verify", "-CAfile", "checked", "src"]),
        ]
        for text in ["patch: **** Only garbage was found in the patch input.",
                     "patch: **** Can't open patch file old : No such file or directory"]:
            samples.append((["patch", "--batch", "src", "old"], 2, text,
                            ["reviewed-patch=checked"], ["patch", "--batch", "--dry-run", "src", "checked"]))
        for argv, status, message, fields, expected in samples:
            with self.subTest(argv=argv, msg=message):
                if not shutil.which(argv[0], path=self.env["PATH"]):
                    continue
                self.assertIsNone(self.diagnose(argv, status, message, scoped=True)["manual_action"])
                self.diagnose(argv, status, message, fields, reject=True)
                report = self.diagnose(argv, status, message, fields, scoped=True)
                self.assertEqual(report["manual_action"]["argv"], expected)
                for bad in ("../outside", "alias", "old", "--force"):
                    invalid = [fields[0].split("=")[0] + "=" + bad, *fields[1:]]
                    self.diagnose(argv, status, message, invalid, scoped=True, reject=True)
        self.assertFalse((self.root / "copy").exists())
        self.assertEqual((self.root / "old").read_bytes(), b"preserve")
        self.assertEqual((self.root / "src").read_bytes(), b"contents")

    def test_restricted_review(self):
        for argv, status, msg, field, expected in [
            (["awk", "BEGIN { col=-2; print $col }"], 2,
             'awk: run time error: negative field index $-2\n\tFILENAME="" FNR=0 NR=0',
             "field=3", ["awk", "BEGIN { col=3; print $col }"]),
            (["awk", "BEGIN { print mystery(81) }"], 2, "awk: line 2: function mystery never defined",
             "builtin=sqrt", ["awk", "BEGIN { print sqrt(81) }"]),
            (["make", "unknown"], 2, "make: *** No rule to make target 'unknown'.  Stop.",
             "reviewed-target=docs", ["make", "docs"]),
            (["gzip", "-k", "src"], 2, "gzip: src.gz already exists;\tnot overwritten",
             "stream=stdout", ["gzip", "-c", "src"]),
            (["bzip2", "-k", "src"], 1, "bzip2: Output file src.bz2 already exists.",
             "stream=stdout", ["bzip2", "-c", "src"]),
        ]:
            with self.subTest(argv=argv):
                if not shutil.which(argv[0], path=self.env["PATH"]):
                    continue
                self.assertIsNone(self.diagnose(argv, status, msg)["manual_action"])
                report = self.diagnose(argv, status, msg, [field])
                self.assertEqual(report["manual_action"]["argv"], expected)
                for bad in ("system", "-f", ";id", "0" if argv[0] == "awk" else "--force"):
                    if bad == "system" and argv[0] == "make":
                        continue
                    self.diagnose(argv, status, msg, [field.split("=")[0] + "=" + bad], reject=True)

    @unittest.skipUnless(shutil.which("curl", path=os.defpath), "requires system curl")
    def test_local_routes_preserve_host_and_flags(self):
        base = ["curl", "--noproxy", "*"]
        origin = "http://127.0.0.1:"
        for flags, suffix, code, msg, choice, fixed in [
            ([], "99999", 3, "curl: (3) URL rejected: Port number was not a decimal number between 0 and 65535",
             "port=4000", "4000"),
            (["--connect-timeout", "2"], "1234/name", 7,
             "curl: (7) Failed to connect to 127.0.0.1 port 1234 after 1 ms: Could not connect to server",
             "port=8080", "8080/name"),
            (["--fail"], "4321/old", 22, "curl: (22) The requested URL returned error: 404",
             "route=/public/page", "4321/public/page"),
        ]:
            argv = [*base, *flags, origin + suffix]
            report = self.diagnose(argv, code, msg, [choice])
            self.assertEqual(report["manual_action"]["argv"], [*base, *flags, origin + fixed])
            for field in ["port=0", "port=65536", "route=//other", "route=/../secret", "route=/a?key=x"]:
                self.diagnose(argv, code, msg, [field], reject=True)
            self.diagnose([*base, "-L", *flags, origin + suffix], code, msg, [choice], reject=True)

    def test_reject_unsafe_shapes(self):
        cases = [
            (["dd", "if=src", "of=old", "bs=bad", "conv=notrunc"], 1, "dd: invalid number: 'bad'",
             ["new-output=ok", "bytes=2"]),
            (["awk", "BEGIN { print missing(8); system(cmd) }"], 2,
             "awk: line 2: function missing never defined", ["builtin=int"]),
            (["openssl", "verify", "-CAfile", "ca", "leaf"], 1,
             "Error loading file ca\nAA22:error:01:x509 certificate routines:read:no certificate found:source:3:",
             ["approved-ca=leaf"]),
        ]
        (self.root / "leaf").write_bytes(b"cert")
        for argv, status, text, choices in cases:
            self.diagnose(argv, status, text, choices, scoped=True, reject=True)

    def test_path_roles(self):
        samples = [
            (["dd", "if=read", "of=dest/out"], 1, "dd: failed to open 'read': No such file or directory", "missing_file"),
            (["dd", "if=read", "of=dest/out"], 1, "dd: failed to open 'dest/out': No such file or directory", "missing_directory"),
            (["ln", "doc", "out/link"], 1, "ln: failed to create hard link 'out/link' => 'doc': No such file or directory", "missing_directory"),
            (["sha256sum", "-c", "manifest"], 1, "sha256sum: data: No such file or directory\nsha256sum: WARNING: 1 listed file could not be read", "missing_file"),
            (["sha256sum", "-c", "manifest"], 1, "sha256sum: WARNING: 1 computed checksum did NOT match", "invalid_input"),
            (["date", "-r", "example"], 1, "date: example: No such file or directory", "missing_file"),
            (["stat", "-L", "file"], 1, "stat: cannot stat 'file': No such file or directory", "missing_file"),
        ]
        for args, code, msg, detail in samples:
            with self.subTest(args=args, msg=msg):
                self.assert_detail(args, code, msg, detail)

    def assert_detail(self, args, code, text, category):
        report = self.diagnose(args, code, text)
        self.assertIsNone(report["manual_action"])
        self.assertEqual(report["repair_reasoning"]["category"], category)
        self.assertTrue(report["repair_reasoning"]["post_repair_verification"])
        for status, msg in ((0, text), (130, text), (code, text + "\nadditional error")):
            report = self.diagnose(args, status, msg)
            self.assertFalse((report["repair_reasoning"] or {}).get("recovery"))

    def test_native_parsers_and_projects(self):
        samples = [
            (["make", "docs"], 2, "make: *** No rule to make target 'manual.txt', needed by 'docs'.  Stop.", "dependency_unavailable"),
            (["make", "docs"], 2, "Makefile:9: *** missing separator.  Stop.", "configuration_invalid"),
            (["make", "docs"], 2, "make: *** [Makefile:9: docs] Error 42", "ambiguous"),
            (["perl", "-c", "sample.pl"], 255, "Can't find string terminator \"'\" anywhere before EOF at sample.pl line 4.", "invalid_format"),
            (["perl", "sample.pl"], 255, "Perl v9.2.0 required--this is only v5.40.0, stopped at sample.pl line 2.\nBEGIN failed--compilation aborted at sample.pl line 2.", "version_incompatible"),
            (["python3", "-m", "json.tool", "data"], 1, "Expecting value: line 2 column 1 (char 8)", "invalid_format"),
            (["jq", ".", "file"], 5, "jq: parse error: Invalid literal at line 2, column 9", "invalid_format"),
            (["cc", "source.c", "-lwidget", "-o", "demo"], 1, "ld: cannot find -lwidget: No such file or directory\ncollect2: error: ld returned 1 exit status", "dependency_unavailable"),
        ]
        for args, code, text, category in samples:
            with self.subTest(argv=args):
                if shutil.which(args[0], path=self.env["PATH"]):
                    self.assert_detail(args, code, text, category)

    @unittest.skipUnless(shutil.which("patch", path=os.defpath), "requires system patch")
    def test_dry_run_with_silent_stderr_needs_local_evidence(self):
        argv = ["patch", "--batch", "--dry-run", "data", "delta"]
        (self.root / "delta").write_text("--- data\n+++ data\n@@ -1 +1 @@\n-x\n+y\n")
        self.assertFalse(self.diagnose(argv, 1, "")["repair_reasoning"].get("recovery"))
        for category in ["missing_file", "invalid_input"]:
            report = self.diagnose(argv, 1, "", scoped=True)
            self.assertEqual(report["repair_reasoning"]["category"], category)
            self.assertIsNone(report["manual_action"])
            (self.root / "data").write_text("unchanged\n")
        (self.root / "data").unlink()
        (self.root / "data").symlink_to("delta")
        self.assertFalse(self.diagnose(argv, 1, "", scoped=True)["repair_reasoning"].get("recovery"))

    def test_occupied_output_requires_scoped_regular_files(self):
        (self.root / "src").write_text("input")
        dest = self.root / "existing"
        dest.write_text("previous")
        for argv, msg in [
            (["ln", "src", "existing"], "ln: failed to create hard link 'existing': File exists"),
            (["dd", "if=src", "of=existing", "conv=excl"], "dd: failed to open 'existing': File exists"),
        ]:
            unscoped = self.diagnose(argv, 1, msg)["repair_reasoning"]
            self.assertEqual(unscoped["category"], "resource_conflict")
            self.assertNotIn("occupied_output", unscoped["recovery"])
            scoped = self.diagnose(argv, 1, msg, scoped=True)["repair_reasoning"]
            self.assertEqual(scoped["observed_failure"]["category"], "resource_conflict")
            self.assertEqual(scoped["category"], "invalid_input")
            self.assertEqual(scoped["recovery"]["occupied_output"], "existing")
            self.assertEqual(scoped["required_diagnostic_checks"][0]["resource"], "existing")
        self.assertEqual(dest.read_text(), "previous")
        dest.unlink()
        for state in ("missing", "symlink", "directory"):
            if state == "symlink":
                dest.symlink_to("src")
            if state == "directory":
                dest.unlink()
                dest.mkdir()
            report = self.diagnose(argv, 1, msg, scoped=True)["repair_reasoning"]
            self.assertNotIn("occupied_output", report["recovery"])
            self.assertEqual(report["category"], "resource_conflict")

    def test_verification_without_a_repair(self):
        for argv, status, msg in [
            (["sort", "-c", "list"], 1, "sort: list:2: disorder: first"),
            (["cat", "protected"], 1, "cat: protected: Permission denied"),
            (["jq", ".key", "input"], 5, 'jq: error (at input:0): Cannot index number with string "key"'),
        ]:
            if shutil.which(argv[0], path=self.env["PATH"]):
                report = self.diagnose(argv, status, msg)
                self.assertIsNone(report["manual_action"])
                self.assertTrue(report["repair_reasoning"]["post_repair_verification"])
