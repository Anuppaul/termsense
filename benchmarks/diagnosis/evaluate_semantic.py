#!/usr/bin/env python3
"""Evaluate lexical baseline on authored semantic cases, separately from smoke tests."""
import argparse
import hashlib
import json
from pathlib import Path

from evaluate import evaluate


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/termsense"))
    parser.add_argument("--split", choices=["calibration", "evaluation"], default="evaluation")
    args = parser.parse_args()
    path = Path(__file__).with_name("semantic-cases-v1.jsonl")
    data = path.read_bytes()
    cases = [json.loads(line) for line in data.splitlines() if line.strip()]
    selected = [case for case in cases if case["split"] == args.split]
    report = evaluate(args.binary.resolve(strict=True), selected)
    report["dataset"] = "authored_semantic_v1_not_independent_real_world"
    report["split"] = args.split
    report["dataset_sha256"] = hashlib.sha256(data).hexdigest()
    report["backend"] = "native_lexical"
    print(json.dumps(report, indent=2))
    # Accuracy gaps are measurements, not regression-test failures.
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
