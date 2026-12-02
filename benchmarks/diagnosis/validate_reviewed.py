#!/usr/bin/env python3
"""Evaluate frozen V2 consensus on the reviewed validation partition via Rust."""
import argparse
import hashlib
import json
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

from evaluate_expanded import load_model
from independent_dataset import REVIEW_DOMAINS, UNKNOWN, audit, load, review_domain
from review_dataset import write_new
from train_expanded import ROOT, reviewed


def measure(pairs):
    total = Counter()
    by_label = defaultdict(Counter)
    for expected, candidate in pairs:
        for count in (total, by_label[expected]):
            if expected == UNKNOWN:
                count["unknown"] += 1
                count["unknown_accepted"] += candidate is not None
            else:
                count["known"] += 1
                count["known_correct"] += candidate == expected
                count["known_abstained"] += candidate is None
                count["known_wrong"] += candidate is not None and candidate != expected
    accuracy = total["known_correct"] / total["known"] if total["known"] else None
    false_acceptance = total["unknown_accepted"] / total["unknown"] if total["unknown"] else None
    return {
        "counts": dict(total),
        "per_category": {label: dict(count) for label, count in sorted(by_label.items())},
        "known_accuracy": accuracy,
        "unknown_false_acceptance": false_acceptance,
        "accuracy_targets_met": (
            accuracy is not None and accuracy >= 0.95
            and false_acceptance is not None and false_acceptance <= 0.05
        ),
    }


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def measure_scoped(observations):
    all_pairs = []
    by_domain = {domain: [] for domain in (*REVIEW_DOMAINS, "unassigned")}
    for domain, expected, prediction in observations:
        pair = (expected, prediction)
        all_pairs.append(pair)
        by_domain[domain or "unassigned"].append(pair)
    metrics = measure(all_pairs)
    metrics["per_domain"] = {domain: measure(pairs) for domain, pairs in by_domain.items()}
    return metrics


def candidate(binary, row, model, model_digest, calibration, calibration_digest, scopes):
    command = [
        str(binary), "neural-expanded", row["program"], "--status", str(row["exit_status"]),
        "--model", str(model), "--sha256", model_digest,
        "--calibration", str(calibration), "--calibration-sha256", calibration_digest,
    ]
    process = subprocess.run(command, input=row["text"], text=True, capture_output=True, timeout=10)
    if process.returncode:
        raise ValueError("Native validation failed for an observation")
    report = json.loads(process.stdout)
    decision = report["consensus"]
    accepted = decision["experimental_candidate"]
    if (report["experimental"] is not True or report["candidate"] is not None
            or decision["production_approved"] is not False
            or report["ood"]["accepted"] is not (accepted is not None)
            or (accepted is not None and row["program"] not in scopes.get(accepted, ()))):
        raise ValueError("Native candidate isolation invariant violated")
    return accepted


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reviewed-split", type=Path, required=True)
    parser.add_argument("--model-dir", type=Path, required=True)
    parser.add_argument("--calibration", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/termsense")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)

    dataset_digest = sha256(args.reviewed_split)
    rows = load(args.reviewed_split)
    if sha256(args.reviewed_split) != dataset_digest:
        raise ValueError("Reviewed split changed while loading")
    readiness = audit(rows)
    coverage = readiness["coverage"]
    report = {
        "schema_version": 1,
        "dataset_sha256": dataset_digest,
        "runtime": "native_expanded_v2_consensus_with_ood",
        "status": "blocked",
        "blockers": readiness["blockers"],
        "coverage": coverage,
        "metrics": None,
        "production_approved": False,
    }
    if not coverage["engine_scope_gate_met"]:
        report["blockers"].append("validation_domain_scope_incomplete")
    if readiness["minimum_sample_gate_met"]:
        model, model_digest, _, _, scopes = load_model(args.model_dir)
        training = json.loads((args.model_dir / "report.json").read_text())
        with args.calibration.open("rb") as stream:
            calibration_bytes = stream.read(512 * 1024 + 1)
        if len(calibration_bytes) > 512 * 1024:
            raise ValueError("Calibration report exceeds native size limit")
        frozen = json.loads(calibration_bytes)
        if (training.get("reviewed_split_sha256") != dataset_digest
                or frozen.get("dataset_sha256") != dataset_digest
                or frozen.get("model_sha256") != model_digest
                or frozen.get("production_approved") is not False):
            raise ValueError("Training or calibration provenance differs from the reviewed split")
        reviewed(args.reviewed_split, [dict(id=label, programs=programs) for label, programs in scopes.items()])
        if sha256(args.reviewed_split) != dataset_digest:
            raise ValueError("Reviewed split changed while checking feature isolation")
        if not frozen.get("gates"):
            report["blockers"].append("no_calibrated_classes")
        else:
            binary = args.binary.resolve(strict=True)
            binary_digest = sha256(binary)
            calibration_digest = hashlib.sha256(calibration_bytes).hexdigest()
            metrics = measure_scoped(
                (review_domain(row["expected"], row.get("domain")), row["expected"], candidate(
                    binary, row, model, model_digest, args.calibration, calibration_digest, scopes
                ))
                for row in rows if row["split"] == "validation"
            )
            if sha256(binary) != binary_digest:
                raise ValueError("Native binary changed during validation")
            report.update(
                status="evaluated", metrics=metrics, model_sha256=model_digest,
                calibration_sha256=calibration_digest, binary_sha256=binary_digest,
            )
    write_new(args.output, report)
    if report["blockers"]:
        return 2
    return 0 if report["metrics"]["accuracy_targets_met"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
