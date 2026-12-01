#!/usr/bin/env python3
"""Collect bounded real subprocess outcomes from a fixed local test suite.

No user-supplied shell commands, package installation, network access, or
persistent system changes are intended. Outputs remain local and unreviewed.
A nonzero status and a matching symptom are evidence, not a root-cause label.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

MAX_OUTPUT = 65536
CASES = [
    ("file_missing", "cat", ["missing.txt"], "filesystem.path_missing", r"no such file or directory"),
    ("file_exists", "mkdir", ["existing"], "filesystem.already_exists", r"file exists"),
    ("not_directory", "cat", ["plain.txt/child"], "filesystem.not_directory", r"not a directory"),
    ("is_directory", "cat", ["existing"], "filesystem.is_directory", r"is a directory"),
    ("invalid_option", "ls", ["--termsense-invalid-option"], "shell.argument_error", r"unrecognized option|invalid option"),
    ("git_no_repo", "git", ["status"], "git.repository_missing", r"not a git repository"),
    ("python_missing", "python3", ["-I", "-B", "-c", "import termsense_fixture_nonexistent_5f2a"], "python.module_missing", r"ModuleNotFoundError"),
    ("python_syntax", "python3", ["-I", "-B", "-c", "if :"], "python.syntax_error", r"SyntaxError"),
    ("python_type", "python3", ["-I", "-B", "-c", "1 + 'text'"], "python.type_error", r"TypeError"),
    ("python_value", "python3", ["-I", "-B", "-c", "int('fixture')"], "python.value_error", r"ValueError"),
    ("bash_syntax", "bash", ["--noprofile", "--norc", "-c", "if ; then :; fi"], "shell.syntax_error", r"syntax error"),
    ("bash_missing", "bash", ["--noprofile", "--norc", "-c", "termsense_fixture_nonexistent_5f2a"], "shell.command_not_found", r"command not found"),
    ("node_missing", "node", ["-e", "require('termsense-fixture-nonexistent-5f2a')"], "node.module_missing", r"MODULE_NOT_FOUND|Cannot find module"),
    ("node_type", "node", ["-e", "null.fixture"], "node.type_error", r"TypeError"),
]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.expanduser().resolve()
    # No implicit overwrite or upload. Parent permissions are the user's choice.
    output.parent.mkdir(parents=True, exist_ok=True)
    records, skipped = [], []
    with tempfile.TemporaryDirectory(prefix="termsense-fixture-") as tmp:
        root = Path(tmp)
        (root / "existing").mkdir()
        (root / "plain.txt").write_text("fixture\n", encoding="utf-8")
        (root / "home").mkdir()
        env = {
            "PATH": "/usr/bin:/bin",
            "HOME": str(root / "home"),
            "LC_ALL": "C",
            "LANG": "C",
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_CEILING_DIRECTORIES": str(root),
        }
        for name, program, argv, label, pattern in CASES:
            exe = shutil.which(program, path=env["PATH"])
            if exe is None:
                skipped.append({"case": name, "reason": "program_unavailable"})
                continue
            # Each invocation has a separate output file; never execute captured text.
            capture = root / "capture"
            try:
                with capture.open("wb") as stream:
                    run = subprocess.run([exe, *argv], cwd=root, env=env,
                                         stdin=subprocess.DEVNULL, stdout=stream,
                                         stderr=subprocess.STDOUT, timeout=5, check=False)
                with capture.open("rb") as stream:
                    raw = stream.read(MAX_OUTPUT + 1)
            except (OSError, subprocess.TimeoutExpired):
                skipped.append({"case": name, "reason": "execution_failed_or_timeout"})
                continue
            if len(raw) > MAX_OUTPUT:
                skipped.append({"case": name, "reason": "output_limit"})
                continue
            text = raw.decode("utf-8", errors="replace").replace(tmp, "<fixture>")
            text = re.sub(r"[\x00-\x08\x0b-\x1f\x7f]", "", text).strip()
            if run.returncode <= 0 or not re.search(pattern, text, re.I):
                skipped.append({"case": name, "reason": "unexpected_outcome"})
                continue
            records.append({
                "schema_version": 1, "id": "local-fixture-" + name,
                "program": program, "text": text, "exit_status": run.returncode,
                "proposed_label": label, "assertion": "observed_failure",
                "provenance": "controlled_local_execution",
                "group": "fixture:" + name, "review_state": "unreviewed",
                "confirmed_cause": False, "split": "unassigned",
            })
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    with os.fdopen(os.open(output, flags, 0o600), "w", encoding="utf-8") as stream:
        for record in records:
            stream.write(json.dumps(record, ensure_ascii=True) + "\n")
    print(json.dumps({"collected": len(records), "skipped": skipped,
                      "sha256": hashlib.sha256(output.read_bytes()).hexdigest(),
                      "review_required": True, "uploaded": False}, indent=2))


if __name__ == "__main__":
    main()
