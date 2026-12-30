"""Independent human-confirmed repairs for every formerly unverified argv case.

The test oracle is never used in the Rust implementation. Only predeclared
commands are run, and only in disposable fixtures.
"""
import bz2
import gzip
import json
import os
from pathlib import Path
import subprocess
import unittest
from urllib.parse import urlsplit

from evaluate_repair import CASES, expand, fixture, run, visible_state

BIN = Path(os.environ.get("TERMSENSE_TEST_BINARY", Path(__file__).resolve().parents[2] / "target/release/termsense")).resolve()
CHOICES = {
    "tr-empty-replacement": ({"replacement": "b"}, None),
    "awk-negative-field-index": ({"field": "1"}, None),
    "awk-undefined-function": ({"builtin": "sqrt"}, ["BEGIN { print sqrt(4) }"]),
    "find-numeric-depth-required": ({"depth": "1"}, None),
    "find-unknown-file-kind": ({"type": "f"}, None),
    "stat-missing-format-value": ({"field": "size", "file": "item"}, None),
    "diff-malformed-context-count": ({"context": "2"}, None),
    "gzip-overwrite-protected": ({"stream": "stdout"}, None),
    "bzip2-overwrite-protected": ({"stream": "stdout"}, None),
    "xz-insufficient-decoding-memory": ({"memory-mib": "32"}, None),
    "unzip-file-as-destination": ({"new-directory": "new-output"}, ["-n", "valid.zip", "-d", "new-output"]),
    "jq-unbound-filter-variable": ({"string": "local"}, None),
    "openssl-invalid-certificate": ({"certificate": "valid.pem"}, None),
    "openssl-invalid-trust-file": ({"approved-ca": "approved-ca.pem"}, ["verify", "-CAfile", "approved-ca.pem", "valid.pem"]),
    "make-unknown-requested-target": ({"reviewed-target": "main"}, None),
    "date-impossible-month": ({"date": "2024-04-05"}, None),
    "dd-block-size-argument": ({"bytes": "11", "new-output": "fresh.bin"}, ["if=source", "of=fresh.bin", "bs=11", "conv=excl", "status=none"]),
    "dd-exclusive-output-exists": ({"new-output": "new-output"}, None),
    "sha256sum-invalid-manifest-format": ({"trusted-manifest": "checksums"}, None),
    "ln-existing-link-name": ({"new-link": "new-destination"}, ["-T", "source", "new-destination"]),
    "patch-nondiff-input": ({"reviewed-patch": "valid.diff"}, ["--batch", "--dry-run", "report", "valid.diff"]),
    "patch-missing-patch-file": ({"reviewed-patch": "valid.diff"}, ["--batch", "--dry-run", "report", "valid.diff"]),
    "curl-closed-loopback-port": ({"port": "{port}"}, ["--noproxy", "*", "--connect-timeout", "1", "{live_url}"]),
    "curl-remote-response-missing": ({"route": "/"}, None),
    "curl-invalid-port-number": ({"port": "{port}"}, ["--noproxy", "*", "{live_authority}"]),
}


def diagnose(root, settings, command, native, fields):
    invocation = [str(BIN), "dynamic-diagnose", "--status", str(native.returncode), "--observe-root", str(root)]
    for key, value in fields.items():
        invocation.extend(["--repair-input", f"{key}={value}"])
    return subprocess.run([*invocation, "--", *command], input=native.stderr, capture_output=True,
                          cwd=root, env=settings, timeout=20)


@unittest.skipUnless(BIN.is_file(), "compiled executable unavailable")
class GuidedRecovery(unittest.TestCase):
    def test_all_25_operator_confirmed(self):
        cases = {case.id: case for case in CASES}
        self.assertEqual(len(CHOICES), 25)
        for name, (fields, fixed) in CHOICES.items():
            with self.subTest(case=name), fixture(cases[name]) as (root, settings, values, user):
                case = cases[name]
                command = [case.program, *expand(case.args, values)]
                native = run(command, root, settings, user=user)
                self.assertNotEqual(native.returncode, 0)
                if case.setup == "http":
                    values["port"] = str(urlsplit(values["live_url"]).port)
                    values["live_authority"] = values["live_url"].rstrip("/")
                if name == "openssl-invalid-trust-file":
                    # Fixture-only explicitly trusted self-signed certificate,
                    # provided as a separate CA file, never inferred by TermSense.
                    (root / "approved-ca.pem").write_bytes((root / "valid.pem").read_bytes())
                before = visible_state(root)
                chosen = {key: next(expand([value], values)) for key, value in fields.items()}
                result = diagnose(root, settings, command, native, chosen)
                self.assertEqual(result.returncode, 0, (result.stderr, native.stderr))
                report = json.loads(result.stdout)
                self.assertFalse(report["repair_executed"])
                self.assertFalse(report["network_used"])
                self.assertEqual(before, visible_state(root))
                expected = list(expand(fixed if fixed is not None else case.fixed, values))
                self.assertEqual(report["decision"]["recommend"]["argv"], expected, report)
                repaired = run([case.program, *expected], root, settings, user=user)
                self.assertEqual(repaired.returncode, 0, repaired.stderr)
                if name == "gzip-overwrite-protected":
                    self.assertEqual(gzip.decompress(repaired.stdout), (root / "plain").read_bytes())
                if name == "bzip2-overwrite-protected":
                    self.assertEqual(bz2.decompress(repaired.stdout), (root / "plain").read_bytes())
                if name == "awk-undefined-function":
                    self.assertEqual(repaired.stdout.strip(), b"2")
                if case.setup == "http":
                    self.assertEqual(repaired.stdout, b"fixture")
                if case.program == "patch":
                    self.assertEqual((root / "report").read_text(), "before\n")
                print("GUIDED", name, native.returncode, "->", repaired.returncode, flush=True)

    def test_exact_cardinal_words_and_ambiguous_quantities(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            settings = dict(HOME=directory, PATH=os.defpath, LC_ALL="C", TERMSENSE_RESEARCH_OFFLINE="1")
            (root / "left").write_text("same\n")
            (root / "right").write_text("same\n")
            for wrong, fixed in (
                (["find", ".", "-maxdepth", "three"], ["find", ".", "-maxdepth", "3"]),
                (["find", ".", "-mindepth", "zero"], ["find", ".", "-mindepth", "0"]),
                (["diff", "-U", "twenty-seven", "left", "right"], ["diff", "-U", "27", "left", "right"]),
            ):
                with self.subTest(command=wrong):
                    native = run(wrong, root, settings)
                    self.assertNotEqual(native.returncode, 0)
                    report = json.loads(diagnose(root, settings, wrong, native, {}).stdout)
                    self.assertEqual(report["decision"]["recommend"]["argv"], fixed[1:], report)
                    self.assertFalse(report["repair_executed"])
                    self.assertEqual(run(fixed, root, settings).returncode, 0)
                    print("CARDINAL", wrong[0], wrong[2], native.returncode, "-> 0", flush=True)
            for value in ("few", "twenty-", "zero-one"):
                wrong = ["find", ".", "-maxdepth", value]
                native = run(wrong, root, settings)
                report = json.loads(diagnose(root, settings, wrong, native, {}).stdout)
                self.assertNotIn("recommend", report["decision"])

    def test_same_origin_route_and_rejected_request_shapes(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            settings = dict(HOME=directory, PATH=os.defpath, LC_ALL="C", TERMSENSE_RESEARCH_OFFLINE="1")
            native = subprocess.CompletedProcess([], 22, b"", b"curl: (22) The requested URL returned error: 404\n")
            flags = ["curl", "--fail", "--silent", "--show-error", "--max-time", "8"]
            command = [*flags, "https://docs.python.org/3/missing.html"]
            report = json.loads(diagnose(root, settings, command, native, {"route": "/3/library/venv.html"}).stdout)
            self.assertEqual(report["decision"]["recommend"]["argv"], [*flags[1:], "https://docs.python.org/3/library/venv.html"])
            self.assertFalse(report["network_used"])
            for route in ("//other.example.com/a", "/../other", "/query?x=1", "/#fragment", "/path%2fsecret"):
                with self.subTest(route=route):
                    result = diagnose(root, settings, command, native, {"route": route})
                    self.assertNotEqual(result.returncode, 0)
            for bad in (
                [*flags, "https://user:pass@docs.python.org/3/missing.html"],
                [*flags, "--output", "download", command[-1]],
                [*flags, "--location", command[-1]],
                [*flags, "http://192.168.1.1/missing"],
                [*flags, "http://2130706433/missing"],
            ):
                with self.subTest(command=bad):
                    self.assertNotEqual(diagnose(root, settings, bad, native, {"route": "/docs"}).returncode, 0)
