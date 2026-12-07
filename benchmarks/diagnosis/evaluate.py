#!/usr/bin/env python3
"""Measure the native lexical CLI on synthetic smoke cases, not a held-out AI test."""
import argparse
import json
import math
import subprocess
import time
from pathlib import Path


def evaluate(binary, cases):
    known = unknown = top1 = top3 = false_accept = answered = 0
    durations = []
    failures = []
    for case in cases:
        start = time.perf_counter_ns()
        run = subprocess.run(
            [str(binary), "retrieve", case["program"]],
            input=case["text"],
            text=True,
            capture_output=True,
            timeout=5,
            check=True,
        )
        durations.append((time.perf_counter_ns() - start) / 1_000_000)
        response = json.loads(run.stdout)
        if response["confirmed_cause"] is not False:
            raise ValueError("Retrieval must never confirm a root cause")
        ids = [item["id"] for item in response["candidates"]]
        if len(ids) > 3 or len(ids) != len(set(ids)):
            raise ValueError("Invalid candidate list")
        expected = case["expected"]
        answered += bool(ids)
        if expected is None:
            unknown += 1
            false_accept += bool(ids)
            correct = not ids
        else:
            known += 1
            top1 += bool(ids and ids[0] == expected)
            top3 += expected in ids
            correct = bool(ids and ids[0] == expected)
        if not correct:
            failures.append({"id": case["id"], "expected": expected, "returned": ids})
    if not known or not unknown:
        raise ValueError("Both known and unknown cases are required")
    durations.sort()
    return {
        "dataset": "synthetic_smoke_only",
        "cases": len(cases),
        "known": known,
        "unknown": unknown,
        "top1_accuracy": top1 / known,
        "top3_recall": top3 / known,
        "unknown_false_acceptance": false_accept / unknown,
        "coverage": answered / len(cases),
        "cold_cli_p50_ms": durations[math.ceil(len(durations) * 0.50) - 1],
        "cold_cli_p95_ms": durations[math.ceil(len(durations) * 0.95) - 1],
        "binary_bytes": binary.stat().st_size,
        "failures": failures,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/termsense"))
    parser.add_argument("--cases", type=Path, default=Path(__file__).with_name("cases.jsonl"))
    args = parser.parse_args()
    cases = [json.loads(line) for line in args.cases.read_text(encoding="utf-8").splitlines() if line.strip()]
    report = evaluate(args.binary.resolve(strict=True), cases)
    print(json.dumps(report, indent=2))
    return 1 if report["failures"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
