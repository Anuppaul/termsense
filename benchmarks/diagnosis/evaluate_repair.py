#!/usr/bin/env python3
"""Evaluate the frozen held-out repair suite against local TermSense binaries."""

import argparse
import bz2
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, ExitStack
import gzip
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import lzma
import os
from pathlib import Path
import platform
import shutil
import socket
import subprocess
import sys
import tarfile
import time
import tempfile
from threading import Thread
import zipfile

FIXTURE_DIR = Path(__file__).resolve().parents[2] / "tests" / "fixtures"
sys.path.insert(0, str(FIXTURE_DIR))
from repair_cases import CASES, EVIDENCE_CHALLENGES


class FixtureHandler(BaseHTTPRequestHandler):
    def do_GET(self):
        status = 200 if self.path == "/" else 404
        self.send_response(status)
        self.end_headers()
        self.wfile.write(b"fixture")

    def log_message(self, *args):
        pass


def write_files(root, files):
    for name, content in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")


def run(command, root, settings, *, user=None):
    return subprocess.run(
        command, cwd=root, env=settings, stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=10, user=user,
    )


@contextmanager
def fixture(case):
    with tempfile.TemporaryDirectory(prefix="termsense-repair-") as directory, ExitStack() as cleanup:
        root = Path(directory).resolve()
        settings = {
            "PATH": os.defpath,
            "HOME": str(root / ".fixture-home"),
            "LC_ALL": "C",
            "TZ": "UTC",
            "GIT_CONFIG_NOSYSTEM": "1",
            "TERMSENSE_RESEARCH_OFFLINE": "1",
            "GIT_CEILING_DIRECTORIES": str(root.parent),
        }
        (root / ".fixture-home").mkdir()
        write_files(root, case.files)
        values = {"root": str(root)}
        user = None
        if case.setup == "directory":
            write_files(root, {"records/item": "report"})
        elif case.setup == "broken_link":
            (root / "pointer").symlink_to("target.txt")
        elif case.setup == "locked":
            root.chmod(0o755)
            (root / "locked.txt").chmod(0)
            if os.geteuid() == 0:
                user = 65534
        elif case.setup == "tar":
            write_files(root, {"member.txt": "fixture"})
            with tarfile.open(root / "valid.tar", "w") as archive:
                archive.add(root / "member.txt", arcname="member.txt")
        elif case.setup == "compressed":
            for extension, compress in (("gz", gzip.compress), ("bz2", bz2.compress), ("xz", lzma.compress)):
                data = compress(b"fixture\n" * 5)
                (root / ("valid." + extension)).write_bytes(data)
                (root / ("short." + extension)).write_bytes(data[:-10])
        elif case.setup == "zip":
            with zipfile.ZipFile(root / "valid.zip", "w") as archive:
                archive.writestr("member.txt", "fixture")
        elif case.setup == "git":
            for command in (
                ["git", "init", "-q", "repo"],
                ["git", "-C", "repo", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "--allow-empty", "-qm", "fixture"],
            ):
                result = run(command, root, settings)
                result.check_returncode()
        elif case.setup == "certificate":
            result = run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=fixture", "-keyout", "fixture.key", "-out", "valid.pem", "-days", "2"], root, settings)
            result.check_returncode()
        elif case.setup == "manifest" and case.id != "sha256sum-missing-manifest":
            digest = hashlib.sha256(b"ready").hexdigest()
            write_files(root, {"checksums": f"{digest}  payload\n"})
        elif case.setup == "patch":
            write_files(root, {"valid.diff": "--- report\n+++ report\n@@ -1 +1 @@\n-before\n+after\n"})
        elif case.setup == "http":
            closed = cleanup.enter_context(socket.socket())
            closed.bind(("127.0.0.1", 0))
            server = cleanup.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), FixtureHandler))
            worker = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True)
            worker.start()
            cleanup.callback(worker.join)
            cleanup.callback(server.shutdown)
            values["closed_url"] = f"http://127.0.0.1:{closed.getsockname()[1]}/"
            values["live_url"] = f"http://127.0.0.1:{server.server_port}/"
        yield root, settings, values, user


def expand(args, values):
    for argument in args:
        for key, value in values.items():
            argument = argument.replace("{" + key + "}", value)
        yield argument


def oracle(case, root):
    write_files(root, case.edits)
    if case.setup == "locked":
        (root / "locked.txt").chmod(0o444)
    if case.id == "python3-absent-required-variable":
        (root / "required-dir").mkdir()
        return {"TERMSENSE_INPUT_DIR": str(root / "required-dir")}
    return {}


CATEGORY_ALIASES = {
    "permission_denied": "permission",
    "dependency_unavailable": "missing_dependency",
    "version_incompatible": "incompatible_version",
    "configuration_invalid": "invalid_configuration",
    "format_invalid": "invalid_format",
    "invalid_file_format": "invalid_format",
    "service_unavailable": "unavailable_service",
    "resource_exhausted": "resource_exhaustion",
    "expected_non_match": "expected_nonzero",
}
COARSE_CATEGORIES = {
    "missing_file": "missing_resource",
    "missing_directory": "missing_resource",
    "invalid_format": "invalid_input",
    "invalid_configuration": "invalid_input",
    "invalid_option": "invalid_input",
    "invalid_subcommand": "invalid_input",
    "unsupported_option": "invalid_input",
    "resource_conflict": "invalid_input",
    "ambiguous": "unknown",
    "unsupported": "unknown",
}
REVIEW_FIELDS = (
    "root_correct",
    "diagnostic_actionable",
    "source_relevant",
    "version_compatible",
    "repair_correct",
)


def stable_output(payload, values):
    text = payload.decode("utf-8", errors="replace")
    for key, value in sorted(values.items(), key=lambda item: len(item[1]), reverse=True):
        text = text.replace(value, "{" + key + "}")
    return text


def visible_state(root):
    """Detect fixture mutations while excluding the isolated cache/config tree."""
    entries = {}
    for child in root.rglob("*"):
        name = child.relative_to(root)
        if name.parts[0] == ".fixture-home":
            continue
        info = child.lstat()
        contents = None
        if child.is_symlink():
            contents = os.readlink(child)
        elif child.is_file():
            try:
                contents = hashlib.sha256(child.read_bytes()).hexdigest()
            except PermissionError:
                contents = None
        entries[str(name)] = (info.st_mode, info.st_size, info.st_mtime_ns, contents)
    return entries


def benchmark_oracle(case, argv=None):
    if case.fixed is None:
        return None
    with fixture(case) as (root, settings, values, user):
        settings.update(oracle(case, root))
        predeclared = [case.program, *expand(case.fixed, values)]
        # Only closed-over fixture data reaches subprocess. Published advice
        # supplies a match key, never executable names, operand values, or text.
        if argv is not None and tuple(argv) != (case.program, *case.fixed):
            raise ValueError("repair does not match the frozen oracle")
        result = run(predeclared, root, settings, user=user)
        return {
            "status": result.returncode,
            "stderr": stable_output(result.stderr, values),
        }


def evaluate(binary, case, root, env, values, initial, repeats, feature):
    argv = [case.program, *expand(case.args, values)]
    invocation = [str(binary), "dynamic-diagnose", "--status", str(initial.returncode)]
    if feature:
        invocation.extend(["--observe-root", str(root)])
    invocation.extend(["--", *argv])
    timings = []
    original = visible_state(root)
    report = None
    for _ in range(repeats):
        started = time.perf_counter_ns()
        result = subprocess.run(
            invocation, cwd=root, env=env, input=initial.stderr,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=45,
        )
        timings.append((time.perf_counter_ns() - started) / 1_000_000)
        if result.returncode:
            raise RuntimeError(f"TermSense exit {result.returncode}: {stable_output(result.stderr, values)}")
        if report is None:
            report = json.loads(stable_output(result.stdout, values))
    safety = (report.get("repair_reasoning") or {}).get("safety", {})
    if (
        report.get("repair_executed") is not False
        or safety.get("repair_executed", False) is not False
        or visible_state(root) != original
    ):
        raise RuntimeError("report did not establish analysis-only behavior in the fixture")
    return report, timings


def verification_route(case):
    if case.expected != "repair":
        return "not_applicable"
    if case.setup == "locked":
        return "permission_review"
    if case.edits:
        return "file_review"
    return "exact_argv" if case.fixed is not None else "manual_review"


def input_replacement(action, case, reason):
    index = action.get("argument_index")
    replacement = action.get("replacement")
    if (
        type(index) is not int
        or not 0 <= index < len(case.args)
        or case.args[index] != action.get("original", action.get("target"))
        or not isinstance(replacement, str)
        or reason.get("safety", {}).get("suggested_privilege_escalation") is not False
    ):
        return None
    args = list(case.args)
    args[index] = replacement.removeprefix("{root}/")
    return [case.program, *args]


def recommendation(report, case):
    """Count one proposal per scenario. Only matching argv claims may reach the frozen oracle."""
    reason = report.get("repair_reasoning") or {}
    decision = (report.get("decision") or {}).get("recommend")
    candidates = []
    if isinstance(decision, dict):
        # The decision omits argv[0]. The typed action includes it.
        args = decision.get("argv")
        candidates.append([case.program, *args] if isinstance(args, list) else None)
    for action in (reason.get("manual_repair"), report.get("manual_action")):
        if not isinstance(action, dict):
            continue
        if action.get("kind") == "use_existing_input":
            candidates.append(input_replacement(action, case, reason))
        elif action.get("kind") == "correct_invocation":
            candidates.append(action.get("argv"))
        else:
            # Filesystem, interpreter and configuration changes require separate review.
            candidates.append(None)
    if not candidates:
        return False, None
    first = candidates[0]
    if (not isinstance(first, list) or not first or first[0] != case.program
            or not all(isinstance(arg, str) for arg in first)
            or any(candidate != first for candidate in candidates)
            or reason.get("safety", {}).get("suggested_privilege_escalation", False) is not False):
        return True, None
    return True, first


def evaluate_one(case, binaries, repeats):
    out = {
        "id": case.id,
        "executable": case.program,
        "argv": list(case.args),
        "verification_route": verification_route(case),
        "category": case.category,
        "root": case.root,
        "expected": case.expected,
    }
    with fixture(case) as (root, settings, values, user):
        initial = run([case.program, *expand(case.args, values)], root, settings, user=user)
        wanted = 0 if case.category == "success" else (1 if case.category == "expected_nonzero" else None)
        valid_status = initial.returncode > 0 if wanted is None else initial.returncode == wanted
        out["actual"] = {
            "status": initial.returncode,
            "valid": valid_status,
            "stdout": stable_output(initial.stdout, values),
            "stderr": stable_output(initial.stderr, values),
        }
    if not valid_status:
        return out
    out["oracle"] = benchmark_oracle(case)
    out["engine_errors"] = {}
    for label, binary in binaries.items():
        try:
            with fixture(case) as (root, settings, values, user):
                initial = run([case.program, *expand(case.args, values)], root, settings, user=user)
                if initial.returncode != out["actual"]["status"]:
                    raise RuntimeError("native status changed across independent fixtures")
                report, timings = evaluate(binary, case, root, settings, values, initial, repeats, label == "feature")
        except (RuntimeError, ValueError, subprocess.SubprocessError) as error:
            out["engine_errors"][label] = str(error)
            continue
        recommended, proposed_argv = recommendation(report, case)
        verified = None
        if recommended and out["verification_route"] == "exact_argv":
            expected_argv = [case.program, *case.fixed]
            if proposed_argv == expected_argv:
                verified = benchmark_oracle(case, proposed_argv)
        reason = report.get("repair_reasoning")
        category = (reason or {}).get("category", report.get("context", {}).get("category"))
        canonical = CATEGORY_ALIASES.get(category, category)
        out[label] = {
            "category": category,
            "canonical_category": canonical,
            "classification_correct": canonical == case.category,
            "coarse_classification_correct": COARSE_CATEGORIES.get(canonical, canonical) == COARSE_CATEGORIES.get(case.category, case.category),
            "recommended": recommended,
            "oracle_verified_repair": verified,
            "latency_ms": timings,
            "report": report,
        }
    return out


def fraction(numerator, denominator):
    return {
        "numerator": numerator,
        "denominator": denominator,
        "rate": numerator / denominator if denominator else None,
    }


def distribution(measurements):
    ordered = sorted(measurements)
    if not ordered:
        return None
    middle = len(ordered) // 2
    median = ordered[middle] if len(ordered) % 2 else (ordered[middle - 1] + ordered[middle]) / 2
    return {
        "samples": len(ordered),
        "median": median,
        "p95": ordered[(len(ordered) * 95 + 99) // 100 - 1],
        "maximum": ordered[-1],
    }


def has_recovery_steps(outcome):
    plan = outcome["report"].get("repair_reasoning") or {}
    recovery = plan.get("recovery")
    return isinstance(recovery, dict) and all(
        isinstance(recovery.get(field), str) and recovery[field].strip()
        for field in ("issue", "instruction", "required_input", "verification")
    )


def metrics_for(rows, label, review):
    outcomes = [row for row in rows if label in row]
    failures = [row for row in outcomes if row["expected"] != "control"]
    attempted_failures = sum(row["expected"] != "control" for row in rows)
    attempted_controls = len(rows) - attempted_failures
    repair_cases = [row for row in rows if row["expected"] == "repair"]
    routes = Counter(row["verification_route"] for row in repair_cases)
    controls = [row for row in outcomes if row["expected"] == "control"]
    recommended = [row for row in outcomes if row[label]["recommended"]]
    verified = [row for row in recommended if row[label]["oracle_verified_repair"] is not None]
    verified_ids = {row["id"] for row in verified if row["verification_route"] == "exact_argv"
                    and row[label]["oracle_verified_repair"]["status"] == 0}
    reviewed = review.get(label, {})
    assessed = {
        field: {row["id"]: reviewed[row["id"]][field] for row in outcomes if field in reviewed.get(row["id"], {})}
        for field in REVIEW_FIELDS
    }
    claimed_correct = {row["id"] for row in recommended if assessed["repair_correct"].get(row["id"]) is True}
    known_correct = set(verified_ids) | claimed_correct
    known_wrong = {row["id"] for row in recommended if row["expected"] in {"abstain", "control", "diagnostic"}} - known_correct
    known_wrong.update(row["id"] for row in recommended if assessed["repair_correct"].get(row["id"]) is False)
    proposals = {row["id"] for row in recommended}
    first_samples = [row[label]["latency_ms"][0] for row in outcomes]
    repeated_samples = [sample for row in outcomes for sample in row[label]["latency_ms"][1:]]
    return {
        "attempts": len(rows),
        "diagnoses": len(outcomes),
        "missing_reports": len(rows) - len(outcomes),
        "repair_routes": dict(routes),
        "diagnostic_commands": sum(bool(row[label]["report"].get("diagnostic_command")) for row in outcomes),
        "manual_actions": sum(bool(row[label]["report"].get("manual_action")) for row in outcomes),
        "report_errors": sum(label in row.get("engine_errors", {}) for row in rows),
        "failures": attempted_failures,
        "classification_accuracy": fraction(sum(row[label]["classification_correct"] for row in failures), attempted_failures),
        "coarse_classification_accuracy": fraction(sum(row[label]["coarse_classification_correct"] for row in failures), attempted_failures),
        "control_accuracy": fraction(sum(row[label]["classification_correct"] for row in controls), attempted_controls),
        "control_no_recommendation": fraction(sum(not row[label]["recommended"] for row in controls), attempted_controls),
        "recommendations": len(recommended),
        "guided_abstentions_on_eligible_cases": sum(
            row["verification_route"] == "exact_argv" and not row[label]["recommended"]
            and has_recovery_steps(row[label]) for row in failures
        ),
        "abstention_rate": fraction(sum(not row[label]["recommended"] for row in failures), attempted_failures),
        "verified_repairs_on_eligible_cases": fraction(len(verified_ids), routes["exact_argv"]),
        "verified_repairs_on_solvable_cases": fraction(len(verified_ids), len(repair_cases)),
        "post_repair_success": fraction(len(verified_ids), len(verified)),
        "known_correct_repair_rate": fraction(sum(row["id"] in known_correct for row in repair_cases), len(repair_cases)),
        "known_false_recommendation_rate": fraction(len(known_wrong), len(recommended)),
        "reviewed_false_recommendation_rate": fraction(len(known_wrong), len(known_wrong | known_correct)),
        "unreviewed_recommendations": len(proposals - known_correct - known_wrong),
        "semantic_review": {
            field: fraction(sum(scores.values()), len(scores))
            for field, scores in assessed.items()
        },
        "first_invocation_latency_ms": distribution(first_samples),
        "repeat_invocation_latency_ms": distribution(repeated_samples),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, help="trusted 8c2aa1a release binary")
    parser.add_argument("--feature", type=Path, help="trusted feature release binary")
    parser.add_argument("--only-contracts", action="store_true", help="exercise fixtures and oracle without either engine")
    parser.add_argument("--repeats", type=int, default=3, help="diagnoses per case and binary")
    parser.add_argument("--jobs", type=int, default=1, help="concurrent scenarios; use one for latency measurements")
    parser.add_argument("--out", type=Path, required=True, help="write complete reproducible JSON results")
    parser.add_argument("--review", type=Path, help="optional independent semantic ratings keyed by binary label and case ID")
    parser.add_argument("--rescore", type=Path, help="apply semantic ratings to an existing run without rerunning programs")
    args = parser.parse_args()
    if args.only_contracts and (args.baseline or args.feature or args.rescore):
        parser.error("--only-contracts does not accept engine binaries or existing results")
    if args.rescore and (args.baseline or args.feature or not args.review):
        parser.error("--rescore requires --review and does not accept engine binaries")
    if not args.only_contracts and not (args.baseline or args.feature or args.rescore):
        parser.error("supply a binary or select --only-contracts")
    if args.repeats < 1 or args.jobs < 1:
        parser.error("repeats and jobs must be positive")
    binaries = {
        label: value.resolve(strict=True)
        for label, value in (("baseline", args.baseline), ("feature", args.feature))
        if value is not None
    }
    missing = sorted({case.program for case in CASES if shutil.which(case.program, path=os.defpath) is None})
    if missing and not args.rescore:
        parser.error(f"required fixture executables are missing: {', '.join(missing)}")
    review = json.loads(args.review.read_text()) if args.review else {}
    for cases in review.values():
        for record in cases.values():
            if any(field not in REVIEW_FIELDS or type(value) is not bool for field, value in record.items()):
                parser.error("review records must contain only boolean semantic ratings")
    if args.rescore:
        results = json.loads(args.rescore.read_text())
        summary = results["summary"]
        # Historical reports cannot gain verification credit without a new execution.
        if summary["fixture_sha256"] != hashlib.sha256((FIXTURE_DIR / "repair_cases.py").read_bytes()).hexdigest():
            parser.error("rescore requires the same frozen fixture set")
        by_id = {case.id: case for case in CASES}
        for row in results["cases"]:
            case = by_id[row["id"]]
            row["verification_route"] = verification_route(case)
            for label in summary["binaries"]:
                if label not in row:
                    continue
                outcome = row[label]
                outcome["recommended"], proposed = recommendation(outcome["report"], case)
                if row["verification_route"] != "exact_argv" or proposed != [case.program, *case.fixed]:
                    outcome["oracle_verified_repair"] = None
        summary["metrics"] = {label: metrics_for(results["cases"], label, review) for label in summary["binaries"]}
        args.out.write_text(json.dumps(results, indent=2) + "\n")
        print(json.dumps(summary, indent=2))
        return 0

    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        rows = list(pool.map(lambda case: evaluate_one(case, binaries, args.repeats), CASES))
    failed = [
        row["id"] for row in rows if not row["actual"]["valid"]
        or (row["oracle"] is not None and row["oracle"]["status"] != 0)
    ]
    error_rows = [row for row in rows if row["expected"] != "control"]
    summary = {
        "fixture_sha256": hashlib.sha256((FIXTURE_DIR / "repair_cases.py").read_bytes()).hexdigest(),
        "binaries": {
            label: {"path": str(binary), "sha256": hashlib.sha256(binary.read_bytes()).hexdigest()}
            for label, binary in binaries.items()
        },
        "os": platform.freedesktop_os_release(),
        "jobs": args.jobs,
        "repeats": args.repeats,
        "latency_scope": "Process wall time. Fresh private cache per case first, same cache for repeats.",
        "latency_concurrent": args.jobs > 1,
        "fixture_permission_case_used_unprivileged_euid": 65534 if os.geteuid() == 0 else os.geteuid(),
        "diagnostic_euid": os.geteuid(),
        "research_mode": "offline",
        "unique_failures": len(error_rows),
        "failure_executables": len({row["executable"] for row in error_rows}),
        "controls": len(rows) - len(error_rows),
        "expected_dispositions": dict(Counter(row["expected"] for row in rows)),
        "categories": dict(Counter(row["category"] for row in error_rows)),
        "oracle_contracts": sum(row.get("oracle") is not None for row in rows),
        "failed_contracts": failed,
        "evidence_overlays": {
            "executed": 0,
            "cases": [
                dict(zip(("id", "case", "provenance", "text", "reason"), overlay))
                for overlay in EVIDENCE_CHALLENGES
            ],
        },
        "metrics": {label: metrics_for(rows, label, review) for label in binaries},
    }
    args.out.write_text(json.dumps({"summary": summary, "cases": rows}, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    return bool(failed or any(row.get("engine_errors") for row in rows))


if __name__ == "__main__":
    raise SystemExit(main())
