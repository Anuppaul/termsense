#!/usr/bin/env python3
"""Evaluate frozen V2 consensus on the reviewed validation partition via Rust."""
import argparse
import hashlib
import json
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

from evaluate_expanded import load_model
from independent_dataset import (
    CONTROLLED, FIELD, REVIEW_DOMAINS, UNKNOWN, add_evaluation_options, audit,
    load_for_evaluation, review_domain,
)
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
                count["unknown_abstained"] += candidate is None
            else:
                count["known"] += 1
                count["known_correct"] += candidate == expected
                count["known_abstained"] += candidate is None
                count["known_wrong"] += candidate is not None and candidate != expected
    accuracy = total["known_correct"] / total["known"] if total["known"] else None
    false_acceptance = total["unknown_accepted"] / total["unknown"] if total["unknown"] else None
    count = total["known"] + total["unknown"]
    return {
        "counts": dict(total),
        "per_category": {label: dict(count) for label, count in sorted(by_label.items())},
        "known_accuracy": accuracy,
        "unknown_false_acceptance": false_acceptance,
        "known_incorrect_classification_rate": total["known_wrong"] / total["known"] if total["known"] else None,
        "incorrect_classification_rate": (total["known_wrong"] + total["unknown_accepted"]) / count if count else None,
        "known_abstention_rate": total["known_abstained"] / total["known"] if total["known"] else None,
        "abstention_rate": (total["known_abstained"] + total["unknown_abstained"]) / count if count else None,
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


def stage_breakdown(outcomes):
    """Account for native rejections separately for known and unknown inputs."""
    counts = {kind: Counter(observations=0, abstained=0) for kind in ("known", "unknown")}
    counts["known"].update(accepted_correct=0, accepted_wrong=0, raw_top_correct=0)
    counts["unknown"]["false_accepted"] = 0
    reasons = {kind: Counter() for kind in counts}
    for row in outcomes:
        kind = "unknown" if row["expected"] == UNKNOWN else "known"
        count = counts[kind]
        count["observations"] += 1
        if kind == "known":
            count["raw_top_correct"] += row["raw_top_label"] == row["expected"]
        if row["accepted"] is None:
            count["abstained"] += 1
            reason = row["ood_reason"]
            if reason == "consensus_withheld":
                reason = row["consensus_reason"]
            reasons[kind][reason] += 1
        elif kind == "unknown":
            count["false_accepted"] += 1
        else:
            count["accepted_correct" if row["accepted"] == row["expected"] else "accepted_wrong"] += 1
    return {kind: dict(count, abstention_reasons=dict(sorted(reasons[kind].items())))
            for kind, count in counts.items()}


def candidate(binary, row, model, model_digest, calibration, calibration_digest, scopes, *, embedded=False):
    model_args = ["--embedded"] if embedded else ["--model", str(model)]
    command = [
        str(binary), "neural-expanded", row["program"], "--status", str(row["exit_status"]),
        *model_args, "--sha256", model_digest,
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
    return accepted, report["top_label"], decision["reason"], report["ood"]["reason"]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reviewed-split", type=Path, required=True)
    parser.add_argument("--model-dir", type=Path, required=True)
    parser.add_argument("--calibration", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/termsense")
    parser.add_argument("--embedded", action="store_true", help="Run validation with the embedded model")
    parser.add_argument("--output", type=Path, required=True)
    add_evaluation_options(parser)
    args = parser.parse_args(argv)
    controlled = args.evidence_class == CONTROLLED
    if controlled and not args.embedded:
        parser.error("Controlled execution requires --embedded and the trained embedded --binary")

    rows, dataset_digest = load_for_evaluation(args.reviewed_split, args.evidence_class, args.dataset_sha256)
    readiness = audit(rows, evidence_class=args.evidence_class)
    coverage = readiness["coverage"]
    held_out = [row for row in rows if row["split"] == "validation"]
    report = {
        "schema_version": 1,
        "dataset_sha256": dataset_digest,
        "evidence_class": args.evidence_class,
        "model_mode": "embedded" if args.embedded else "external",
        "runtime": "native_expanded_v2_consensus_with_ood",
        "status": "blocked",
        "blockers": [*readiness["blockers"], *readiness["class_support"]["blockers"]],
        "coverage": coverage,
        "class_support": readiness["class_support"],
        "metrics": None,
        "production_approved": False,
    }
    if not coverage["engine_scope_gate_met"]:
        report["blockers"].append("validation_domain_scope_incomplete")
    # In the lab, score the actual fail-closed native path even when sample
    # counts or gates prevent treating the measurements as a passing result.
    if readiness["minimum_sample_gate_met"] or (controlled and held_out):
        model, model_digest, _, _, scopes = load_model(args.model_dir)
        training = json.loads((args.model_dir / "report.json").read_text())
        diagnostic_only = training.get("diagnostic_only", False)
        if type(diagnostic_only) is not bool:
            raise ValueError("Training diagnostic_only must be a boolean")
        with args.calibration.open("rb") as stream:
            calibration_bytes = stream.read(512 * 1024 + 1)
        if len(calibration_bytes) > 512 * 1024:
            raise ValueError("Calibration report exceeds native size limit")
        frozen = json.loads(calibration_bytes)
        calibration_diagnostic_only = frozen.get("diagnostic_only", False)
        if type(calibration_diagnostic_only) is not bool:
            raise ValueError("Calibration diagnostic_only must be a boolean")
        if calibration_diagnostic_only != diagnostic_only:
            raise ValueError("Training and calibration diagnostic_only flags differ")
        if diagnostic_only:
            report["blockers"].append("diagnostic_only_training")
        if (training.get("reviewed_split_sha256") != dataset_digest
                or training.get("evidence_class", FIELD) != args.evidence_class
                or frozen.get("dataset_sha256") != dataset_digest
                or frozen.get("model_sha256") != model_digest
                or frozen.get("evidence_class", FIELD) != args.evidence_class
                or frozen.get("production_approved") is not False):
            raise ValueError("Training or calibration provenance differs from the reviewed split")
        reviewed(args.reviewed_split, [dict(id=label, programs=programs) for label, programs in scopes.items()],
                 evidence_class=args.evidence_class, raw_rows=rows)
        if not frozen.get("gates"):
            report["blockers"].append("no_calibrated_classes")
        if frozen.get("gates") or controlled:
            binary = args.binary.resolve(strict=True)
            binary_digest = sha256(binary)
            if controlled and (frozen.get("model_mode") != "embedded"
                               or frozen.get("calibration_binary_sha256") != binary_digest):
                raise ValueError("Controlled validation must use the same embedded executable as calibration")
            calibration_digest = hashlib.sha256(calibration_bytes).hexdigest()
            outcomes = []
            for row in held_out:
                accepted, raw_label, reason, ood_reason = candidate(
                    binary, row, model, model_digest, args.calibration, calibration_digest, scopes,
                    embedded=args.embedded)
                outcomes.append(dict(id=row.get("id"), domain=review_domain(row["expected"], row.get("domain")),
                                     expected=row["expected"], accepted=accepted, raw_top_label=raw_label,
                                     consensus_reason=reason, ood_reason=ood_reason))
            metrics = measure_scoped((row["domain"], row["expected"], row["accepted"]) for row in outcomes)
            if sha256(binary) != binary_digest:
                raise ValueError("Native binary changed during validation")
            report.update(
                status="evaluated", metrics=metrics, model_sha256=model_digest,
                calibration_sha256=calibration_digest, binary_sha256=binary_digest,
                stage_breakdown=stage_breakdown(outcomes),
            )
            if controlled:
                report["outcomes"] = outcomes
    report["validation_gate_met"] = bool(not report["blockers"] and report["metrics"]
                                         and report["metrics"]["accuracy_targets_met"])
    write_new(args.output, report)
    if report["blockers"]:
        return 2
    return 0 if report["metrics"]["accuracy_targets_met"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
