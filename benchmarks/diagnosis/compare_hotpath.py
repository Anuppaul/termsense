#!/usr/bin/env python3
"""Conservative repeatable P95 comparison for measured hot-path changes.

Development decision aid only; does not establish release readiness.
"""
import argparse
import json
import math
from pathlib import Path

MAX_INPUT = 1024 * 1024


def evaluate(data, minimum_improvement_percent=5.0):
    if not isinstance(data, dict) or set(data) != {"scenarios"}:
        raise ValueError("Expected scenarios only")
    if (type(minimum_improvement_percent) not in (int, float)
            or not math.isfinite(minimum_improvement_percent)
            or not 0 < minimum_improvement_percent < 100):
        raise ValueError("Invalid minimum improvement")
    scenarios = data["scenarios"]
    if not isinstance(scenarios, list) or not 1 <= len(scenarios) <= 32:
        raise ValueError("Expected 1 to 32 scenarios")
    names = set()
    results = []
    for scenario in scenarios:
        if (not isinstance(scenario, dict)
                or set(scenario) != {"name", "baseline_p95_ms", "candidate_p95_ms"}):
            raise ValueError("Invalid scenario fields")
        name = scenario["name"]
        if not isinstance(name, str) or not 1 <= len(name) <= 100 or name in names:
            raise ValueError("Invalid or duplicate scenario name")
        names.add(name)
        before, after = scenario["baseline_p95_ms"], scenario["candidate_p95_ms"]
        if (not isinstance(before, list) or not isinstance(after, list)
                or len(before) != len(after) or not 2 <= len(before) <= 16):
            raise ValueError("Each scenario requires 2-16 matched repeats")
        for samples in (before, after):
            if any(type(x) not in (float, int) or not math.isfinite(x) or x <= 0 for x in samples):
                raise ValueError("P95 must be a positive finite number")
        improvements = [(b - c) / b * 100 for b, c in zip(before, after)]
        consistent = all(p >= minimum_improvement_percent for p in improvements)
        results.append(dict(name=name, baseline_p95_ms=before,
                            candidate_p95_ms=after, improvement_percent=improvements,
                            repeatable_improvement=consistent))
    return dict(scenarios=results,
                candidate_performance_accepted=all(r["repeatable_improvement"] for r in results),
                minimum_improvement_percent=minimum_improvement_percent,
                release_gate_evaluated=False,
                note="Repeat P95 is not a confidence interval; safety, parity and release gates remain separate.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--minimum-improvement-percent", type=float, default=5.0)
    args = parser.parse_args()
    with args.input.open("rb") as stream:
        payload = stream.read(MAX_INPUT + 1)
    if len(payload) > MAX_INPUT:
        parser.error("Input exceeds 1 MiB")
    try:
        report = evaluate(json.loads(payload), args.minimum_improvement_percent)
    except (ValueError, UnicodeError) as exc:
        parser.error(str(exc))
    print(json.dumps(report, indent=2))
    return 0 if report["candidate_performance_accepted"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
