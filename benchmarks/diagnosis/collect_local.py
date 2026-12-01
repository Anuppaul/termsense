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
    ("invalid_option", "ls", ["--termsense-invalid-option"], "shell.argument_error", r"unrecognized option|invalid option|unknown option|unexpected argument|unexpected option"),
    ("git_no_repo", "git", ["status"], "git.repository_missing", r"not a git repository"),
    ("python_missing", "python3", ["-I", "-B", "-c", "import termsense_fixture_nonexistent_5f2a"], "python.module_missing", r"ModuleNotFoundError"),
    ("python_syntax", "python3", ["-I", "-B", "-c", "if :"], "python.syntax_error", r"SyntaxError"),
    ("python_type", "python3", ["-I", "-B", "-c", "1 + 'text'"], "python.type_error", r"TypeError"),
    ("python_value", "python3", ["-I", "-B", "-c", "int('fixture')"], "python.value_error", r"ValueError"),
    ("bash_syntax", "bash", ["--noprofile", "--norc", "-c", "if ; then :; fi"], "shell.syntax_error", r"syntax error"),
    ("bash_missing", "bash", ["--noprofile", "--norc", "-c", "termsense_fixture_nonexistent_5f2a"], "shell.command_not_found", r"command not found"),
    ("node_missing", "node", ["-e", "require('termsense-fixture-nonexistent-5f2a')"], "node.module_missing", r"MODULE_NOT_FOUND|Cannot find module"),
    ("node_type", "node", ["-e", "null.fixture"], "node.type_error", r"TypeError"),
    ("stat_missing", "stat", ["absent-stat.txt"], "filesystem.path_missing", "no such file or directory"),
    ("head_missing", "head", ["absent-head.txt"], "filesystem.path_missing", "no such file or directory"),
    ("tail_missing", "tail", ["absent-tail.txt"], "filesystem.path_missing", "no such file or directory"),
    ("wc_missing", "wc", ["absent-wc.txt"], "filesystem.path_missing", "no such file or directory"),
    ("mkdir_parent_missing", "mkdir", ["absent-parent/child"], "filesystem.path_missing", "no such file or directory"),
    ("rmdir_missing", "rmdir", ["absent-dir"], "filesystem.path_missing", "no such file or directory"),
    ("ls_not_directory", "ls", ["plain.txt/child"], "filesystem.not_directory", "not a directory"),
    ("stat_not_directory", "stat", ["plain.txt/child"], "filesystem.not_directory", "not a directory"),
    ("head_is_directory", "head", ["existing"], "filesystem.is_directory", "is a directory"),
    ("tail_is_directory", "tail", ["existing"], "filesystem.is_directory", "is a directory"),
    ("mkdir_existing_file", "mkdir", ["plain.txt"], "filesystem.already_exists", "file exists"),
    ("ln_existing", "ln", ["plain.txt","occupied.txt"], "filesystem.already_exists", "file exists"),
    ("cat_loop", "cat", ["loop-a"], "filesystem.symlink_loop", "too many levels of symbolic links"),
    ("stat_loop", "stat", ["-L","loop-b"], "filesystem.symlink_loop", "too many levels of symbolic links"),
    ("cat_long_name", "cat", ["xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"], "filesystem.name_too_long", "file name too long|filename too long"),
    ("head_invalid_option", "head", ["--termsense-invalid-option"], "shell.argument_error", "unrecognized option|invalid option|unknown option|unexpected argument|unexpected option"),
    ("tail_invalid_option", "tail", ["--termsense-invalid-option"], "shell.argument_error", "unrecognized option|invalid option|unknown option|unexpected argument|unexpected option"),
    ("sort_invalid_option", "sort", ["--termsense-invalid-option"], "shell.argument_error", "unrecognized option|invalid option|unknown option|unexpected argument|unexpected option"),
    ("grep_invalid_option", "grep", ["--termsense-invalid-option"], "shell.argument_error", "unrecognized option|invalid option|unknown option|unexpected argument|unexpected option"),
    ("bash_identifier", "bash", ["--noprofile","--norc","-c","export 1invalid=value"], "shell.invalid_identifier", "not a valid identifier"),
    ("bash_expansion", "bash", ["--noprofile","--norc","-c","set -u; printf '%s' \"$TERMSENSE_MISSING_5F2A\""], "shell.expansion_error", "unbound variable"),
    ("bash_syntax_quote", "bash", ["--noprofile","--norc","-c","echo 'unclosed"], "shell.syntax_error", "unexpected EOF|matching"),
    ("bash_missing_second", "bash", ["--noprofile","--norc","-c","termsense_fixture_unknown_91ab"], "shell.command_not_found", "command not found"),
    ("git_log_no_repo", "git", ["log","-1"], "git.repository_missing", "not a git repository"),
    ("git_branch_no_repo", "git", ["branch"], "git.repository_missing", "not a git repository"),
    ("git_rev_parse_no_repo", "git", ["rev-parse","HEAD"], "git.repository_missing", "not a git repository"),
    ("python_missing_second", "python3", ["-I","-B","-c","import termsense_fixture_nonexistent_a14c"], "python.module_missing", "ModuleNotFoundError"),
    ("python_missing_symbol", "python3", ["-I","-B","-c","from math import termsense_fixture_symbol_5f2a"], "python.import_symbol_missing", "cannot import name"),
    ("python_indent", "python3", ["-I","-B","-c","if True:\npass"], "python.syntax_error", "IndentationError"),
    ("python_syntax_second", "python3", ["-I","-B","-c","def broken("], "python.syntax_error", "SyntaxError"),
    ("python_type_call", "python3", ["-I","-B","-c","1()"], "python.type_error", "TypeError"),
    ("python_type_index", "python3", ["-I","-B","-c","[][None]"], "python.type_error", "TypeError"),
    ("python_value_float", "python3", ["-I","-B","-c","float('fixture-text')"], "python.value_error", "ValueError"),
    ("python_value_unpack", "python3", ["-I","-B","-c","a,b = [1]"], "python.value_error", "ValueError"),
    ("python_file_missing", "python3", ["-I","-B","-c","open('fixture-missing-python.txt')"], "filesystem.path_missing", "FileNotFoundError"),
    ("python_dir_existing", "python3", ["-I","-B","-c","import os; os.mkdir('existing')"], "filesystem.already_exists", "FileExistsError"),
    ("python_not_directory", "python3", ["-I","-B","-c","open('plain.txt/child')"], "filesystem.not_directory", "NotADirectoryError"),
    ("python_is_directory", "python3", ["-I","-B","-c","open('existing')"], "filesystem.is_directory", "IsADirectoryError"),
    ("node_missing_second", "node", ["-e","require('termsense-fixture-nonexistent-a14c')"], "node.module_missing", "MODULE_NOT_FOUND|Cannot find module"),
    ("node_type_call", "node", ["-e","(1)()"], "node.type_error", "TypeError"),
    ("node_type_undefined", "node", ["-e","undefined.fixture"], "node.type_error", "TypeError"),
    ("node_file_missing", "node", ["-e","require('node:fs').readFileSync('fixture-missing-node.txt')"], "filesystem.path_missing", "ENOENT"),
    ("node_directory_exists", "node", ["-e","require('node:fs').mkdirSync('existing')"], "filesystem.already_exists", "EEXIST"),
    ("node_not_directory", "node", ["-e","require('node:fs').readFileSync('plain.txt/child')"], "filesystem.not_directory", "ENOTDIR"),
    ("node_is_directory", "node", ["-e","require('node:fs').readFileSync('existing')"], "filesystem.is_directory", "EISDIR"),
    ("dpkg_bad_archive", "dpkg-deb", ["--info","plain.txt"], "dpkg.package_corrupt", "not a Debian format archive|unexpected end of file|archive has premature member"),
    ("dpkg_empty_archive", "dpkg-deb", ["--info","empty.deb"], "dpkg.package_corrupt", "unexpected end of file|not a Debian format archive"),
    ("gcc_header_missing", "gcc", ["-fsyntax-only","missing-header.c"], "build.header_missing", "No such file or directory"),
    ("gcc_header_second", "gcc", ["-fsyntax-only","missing-header2.c"], "build.header_missing", "No such file or directory"),
    ("make_target_missing", "make", ["-f","empty.make","termsense_missing_target"], "build.target_missing", "No rule to make target"),
    ("make_target_second", "make", ["-f","empty.make","termsense_other_target"], "build.target_missing", "No rule to make target"),
]

def deduplicate(records):
    """Retain one normalized observation; conflicting labels fail closed."""
    unique = {}
    seen_ids = set()
    duplicates = []
    for r in records:
        if r["id"] in seen_ids:
            raise ValueError("Duplicate fixture ID: " + r["id"])
        seen_ids.add(r["id"])
        key = (r["program"], " ".join(r["text"].lower().split()))
        if key in unique:
            prior = unique[key]
            if prior["proposed_label"] != r["proposed_label"]:
                raise ValueError("Conflicting labels for identical normalized observation")
            duplicates.append({"retained": prior["id"], "duplicate": r["id"]})
        else:
            unique[key] = r
    return list(unique.values()), duplicates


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
        (root / "occupied.txt").write_text("occupied\n", encoding="utf-8")
        (root / "loop-a").symlink_to("loop-b")
        (root / "loop-b").symlink_to("loop-a")
        (root / "empty.deb").touch()
        (root / "empty.make").touch()
        (root / "missing-header.c").write_text("#include <termsense_fixture_missing_5f2a.h>\n")
        (root / "missing-header2.c").write_text("#include <termsense_fixture_missing_a14c.h>\n")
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
                "group": "fixture:" + label + ":" + program, "review_state": "unreviewed",
                "confirmed_cause": False, "split": "unassigned",
            })
    raw_count = len(records)
    records, duplicates = deduplicate(records)
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    with os.fdopen(os.open(output, flags, 0o600), "w", encoding="utf-8") as stream:
        for record in records:
            stream.write(json.dumps(record, ensure_ascii=True) + "\n")
    print(json.dumps({"collected": len(records), "matched_before_deduplication": raw_count,
                      "duplicate_observations": duplicates, "skipped": skipped,
                      "sha256": hashlib.sha256(output.read_bytes()).hexdigest(),
                      "review_required": True, "uploaded": False}, indent=2))


if __name__ == "__main__":
    main()
