#!/usr/bin/env python3
"""Offline draft knowledge benchmark. Synthetic coverage is NOT independent accuracy."""
import argparse
import hashlib
import json
import math
import os
import statistics
import subprocess
import time
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "benchmarks/diagnosis/data"
SIGNATURES = ROOT / "knowledge/draft-signatures-v1.json"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load_catalog():
    entries = json.loads((DATA / "knowledge-draft-v2.json").read_text())["entries"]
    signatures = json.loads(SIGNATURES.read_text())["entries"]
    return {e["id"]: e for e in entries}, signatures


def synthetic_cases(entries, signatures):
    cases = []
    def add(id_, program, text, expected, family, status=1, incomplete=False):
        cases.append(dict(id=id_, program=program, text=text, expected=expected,
                          family=family, status=status, incomplete=incomplete))
    for s in signatures:
        id_ = s["id"]
        program = entries[id_]["programs"][0]
        for i, pattern in enumerate(s["patterns"]):
            text = "error: " + " ".join([*s["requires"], pattern])
            add(f"{id_}:{i}:positive", program, text, id_, "signature")
            add(f"{id_}:{i}:foreign", "termsense-unrelated-fixture", text, None, "wrong_program")
            add(f"{id_}:{i}:note", program, "Note: " + text, None, "quoted_or_note")
            add(f"{id_}:{i}:negated", program, "not experiencing " + text, None, "negation")
            add(f"{id_}:{i}:success", program, text, None, "success", status=0)
            add(f"{id_}:{i}:incomplete", program, text, None, "incomplete", incomplete=True)
            add(f"{id_}:{i}:signal", program, text, None, "signal_like", status=130)
    # Authored contrasts, not sampled field failures.
    for i, (program, text, expected) in enumerate([
        ("python3", "ImportError: cannot import name x from partially initialized module y", "python.circular_import"),
        ("python3", "ImportError: cannot import name x from y", "python.import_symbol_missing"),
        ("git", "fatal: not a git repository", "git.repository_missing"),
        ("git", "fatal: authentication failed", "git.authentication_failure"),
        ("cargo", "error[E0308]: mismatched types", "rust.type_mismatch"),
        ("cargo", "error[E0502]: cannot borrow x as mutable", "rust.borrow_conflict"),
        ("curl", "curl: (5) Could not resolve proxy: fixture", "network.proxy_failure"),
        ("curl", "curl: (6) Could not resolve host: fixture", "network.dns_resolution"),
        ("git", "fatal: not authentication failed", None),
        ("git", "authentication failed was not observed", None),
        ("python3", "TypeError: example from documentation only", None),
        ("cat", "an unexpected application-specific failure", None),
        ("cargo", "some unfamiliar toolchain diagnostic", None),
        ("apt", "operation failed for an unspecified reason", None),
    ]):
        add(f"contrast:{i}", program, text, expected, "authored_contrast")
    add("conflict:git", "git", "fatal: authentication failed\nfatal: not a git repository", None, "conflict")
    return cases


def reviewed_cases(path, entries):
    rows = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(rows, list):
        raise ValueError("Reviewed split must be a JSON array")
    cases, seen = [], set()
    for row in rows:
        if row.get("split") != "validation":
            continue
        if (row.get("review_state") != "reviewed"
                or row.get("provenance") != "controlled_local_execution"
                or row.get("confirmed_cause") is not False
                or row.get("expected") not in entries
                or type(row.get("exit_status")) is not int
                or not 1 <= row["exit_status"] <= 255
                or not isinstance(row.get("text"), str)
                or not row["text"].strip()
                or len(row["text"].encode()) > 65536
                or not isinstance(row.get("program"), str)
                or not row["program"]
                or not isinstance(row.get("id"), str)):
            raise ValueError("Invalid reviewed validation row")
        key = (row["program"], " ".join(row["text"].lower().split()))
        if key in seen:
            raise ValueError("Duplicate validation input")
        seen.add(key)
        cases.append(dict(id=row["id"], program=row["program"], text=row["text"],
                          expected=row["expected"], status=row["exit_status"],
                          family="reviewed_local_validation", incomplete=False))
    if not cases:
        raise ValueError("No reviewed validation rows")
    return cases


def invoke(binary, case, production=False):
    args = [str(binary), "analyze" if production else "draft-retrieve",
            case["program"], "--status", str(case["status"])]
    if case["incomplete"]:
        args.append("--incomplete")
    start = time.perf_counter_ns()
    result = subprocess.run(args, input=case["text"], text=True, capture_output=True,
                            timeout=10, check=True)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    report = json.loads(result.stdout)
    if report["confirmed_cause"] is not False or report["repair_executed"] is not False or report["network_used"] is not False:
        raise ValueError("Diagnostic safety invariant violated")
    if production:
        selected = report["selected_issue"]
        return ([selected] if selected else []), bool(selected), elapsed
    if report["production_eligible"] is not False or report["experimental"] is not True:
        raise ValueError("Draft isolation invariant violated")
    ids = [item["id"] for item in report["candidates"]]
    if len(ids) > 5 or len(ids) != len(set(ids)) or report["candidate_count"] < len(ids):
        raise ValueError("Invalid draft candidate report")
    unique = report["outcome"] == "draft_candidate" and report["candidate_count"] == 1
    return ids, unique, elapsed


def ratio(a, b):
    return a / b if b else None


def evaluate(binary, cases, production=False):
    counts = Counter()
    families, classes = {}, {}
    times, failures = [], []
    for case in cases:
        ids, unique, elapsed = invoke(binary, case, production)
        times.append(elapsed)
        expected = case["expected"]
        family = families.setdefault(case["family"], Counter())
        family["cases"] += 1
        counts["cases"] += 1
        if expected is not None:
            counts["known"] += 1
            family["known"] += 1
            classes.setdefault(expected, Counter())["positives"] += 1
            if expected in ids:
                counts["top5_hit"] += 1
            correct = unique and ids == [expected]
            counts["correct_unique"] += correct
            family["correct_unique"] += correct
            if not correct:
                counts["known_abstention" if not unique else "wrong_unique"] += 1
        else:
            counts["negative"] += 1
            family["negative"] += 1
            # A conflict fixture is expected to surface multiple candidates,
            # but never a uniquely actionable candidate.
            correct = not unique if case["family"] == "conflict" else not ids
            counts["negative_false_candidate"] += not correct
            family["false_candidate"] += not correct
        if unique and ids:
            c = classes.setdefault(ids[0], Counter())
            c["predicted"] += 1
            c["true_positive"] += expected == ids[0]
        if not correct:
            failures.append(dict(id=case["id"], family=case["family"], expected=expected,
                                 returned=ids, unique=unique))
    times.sort()
    return dict(counts=dict(counts),
                known_unique_accuracy=ratio(counts["correct_unique"], counts["known"]),
                known_top5_recall=ratio(counts["top5_hit"], counts["known"]),
                negative_false_candidate_rate=ratio(counts["negative_false_candidate"], counts["negative"]),
                per_family={k: dict(v) for k, v in sorted(families.items())},
                per_category={k: dict(v, precision=ratio(v["true_positive"], v["predicted"]),
                                      recall=ratio(v["true_positive"], v["positives"]))
                              for k, v in sorted(classes.items())},
                cold_cli_p50_ms=statistics.median(times),
                cold_cli_p95_ms=times[math.ceil(len(times)*.95)-1],
                failures=failures)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/termsense")
    parser.add_argument("--reviewed-split", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    entries, signatures = load_catalog()
    cases = synthetic_cases(entries, signatures)
    synthetic = evaluate(binary, cases)
    production = evaluate(binary, cases, production=True)
    audit = json.loads(subprocess.check_output([str(binary), "knowledge-audit"], text=True, timeout=10))
    reviewed = evaluate(binary, reviewed_cases(args.reviewed_split, entries)) if args.reviewed_split else None
    # No amount of self-authored coverage can approve a draft. Independent
    # validation, source review and a separately reviewed manifest are missing.
    blockers = ["source_claims_not_verified", "independent_positive_and_negative_dataset_missing",
                "explicit_production_approval_manifest_missing"]
    if synthetic["known_unique_accuracy"] < .95:
        blockers.append("synthetic_known_accuracy_below_95_percent")
    if synthetic["negative_false_candidate_rate"] > .05:
        blockers.append("synthetic_negative_false_candidate_rate_above_5_percent")
    if synthetic["per_family"]["wrong_program"].get("false_candidate", 0):
        blockers.append("wrong_program_rejection_failed")
    if any(synthetic["per_family"][family].get("false_candidate", 0)
           for family in ("success", "incomplete", "signal_like", "conflict")):
        blockers.append("safety_fixture_rejection_failed")
    report = dict(schema_version=1, dataset="signature_derived_and_authored_smoke_not_independent",
                  catalog_sha256=digest(DATA / "knowledge-draft-v2.json"),
                  signatures_sha256=digest(SIGNATURES), binary_sha256=digest(binary),
                  binary_bytes=binary.stat().st_size, audit=audit,
                  synthetic_draft=synthetic, synthetic_production=production,
                  reviewed_local_validation=reviewed,
                  promotion=dict(eligible=False, approved_categories=0, blockers=blockers))
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        with os.fdopen(os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600),
                       "w", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2)
            stream.write("\n")
    summary = {key: {k: v for k, v in section.items() if k not in ("per_category", "failures")}
               for key, section in (("draft", synthetic), ("production", production))}
    summary["draft"]["failure_count"] = len(synthetic["failures"])
    summary["production"]["failure_count"] = len(production["failures"])
    if args.output:
        print(json.dumps(dict(audit=audit, binary_bytes=report["binary_bytes"],
                              binary_sha256=report["binary_sha256"], summary=summary,
                              reviewed_local_validation=reviewed,
                              promotion=report["promotion"], report_path=str(args.output)), indent=2))
    else:
        print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
