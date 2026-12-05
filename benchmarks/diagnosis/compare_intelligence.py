#!/usr/bin/env python3
"""Compare A (core), B (catalog evidence), C (structured), and D (+optional neural).

The model-free gate uses the existing held-out sample minima and all 12 domains.
Only D needs an authenticated model and calibration traceable to development data.
"""

import argparse
import json
import math
import subprocess
import time
from collections import Counter, defaultdict
from pathlib import Path

from evaluate_expanded import load_model
from independent_dataset import (
    CONTROLLED, UNKNOWN, audit, load_for_evaluation, normalize, review_domain,
)
from review_dataset import fingerprint, write_new
from train_expanded import ROOT, build
from train_termsense import features
from validate_reviewed import measure, measure_scoped, sha256

MODES = {"A": "analyze", "B": "evidence-analyze", "C": "interpret", "D": "interpret"}


def architecture_command(mode, baseline, binary, row, neural_args):
    executable = baseline if mode in "AB" else binary
    command = [str(executable), MODES[mode], row["program"], "--status", str(row["exit_status"])]
    if row.get("incomplete", False):
        command.append("--incomplete")
    if mode in "CD":
        command += ["--arg=" + argument for argument in row["execution_evidence"]["arguments"]]
    if mode == "D":
        command.extend(neural_args)
    return command


def diagnostic(mode, report):
    label_key = {"A": "selected_issue", "B": "selected_hypothesis",
                 "C": "diagnostic", "D": "diagnostic"}[mode]
    cause_key = "confirmed_cause" if mode in "AB" else "cause_confirmed"
    safety_flags = ["repair_executed", "network_used"]
    if mode != "A":
        safety_flags += ["production_override", "production_approved", "subprocesses_executed"]
    if (report.get(cause_key) is not False
            or any(report.get(flag) is not False for flag in safety_flags)
            or (mode != "A" and report.get("experimental") is not True)):
        raise ValueError(f"Architecture {mode} violated diagnosis safety invariants")
    neural_ran = report.get("neural_inference_used")
    if (mode != "D" and (neural_ran is not False or report.get("neural") is not None)
            or mode == "D" and neural_ran is not (report.get("neural") is not None)):
        raise ValueError(f"Architecture {mode} reported inconsistent neural activity")
    label = report[label_key]
    reason = report.get("reason", report.get("outcome"))
    if ((label is not None and (not isinstance(label, str) or not label or label == UNKNOWN))
            or not isinstance(reason, str) or not reason):
        raise ValueError(f"Architecture {mode} returned an invalid diagnosis")
    return label, reason


def comparison_metrics(outcomes):
    metrics = measure_scoped((row["domain"], row["expected"], row["selected"]) for row in outcomes)
    grouped = defaultdict(list)
    failures = defaultdict(Counter)
    for row in outcomes:
        expected, selected = row["expected"], row["selected"]
        grouped[expected].append((expected, selected))
        if expected == UNKNOWN and selected is not None:
            failures["unknown_false_accept"][row["reason"]] += 1
        if expected != UNKNOWN and selected != expected:
            kind = "known_abstention" if selected is None else "known_incorrect"
            failures[kind][row["reason"]] += 1

    def summary(pairs):
        result = measure(pairs)
        del result["per_category"]
        return result

    metrics["per_category"] = {label: summary(pairs) for label, pairs in sorted(grouped.items())}
    metrics["fixture_families"] = len({row["family"] for row in outcomes})
    metrics["failure_reasons"] = {kind: dict(counts) for kind, counts in failures.items()}
    unknown = metrics["counts"].get("unknown", 0)
    metrics["unknown_rejection_rate"] = (
        metrics["counts"].get("unknown_abstained", 0) / unknown if unknown else None)
    elapsed = sorted(row["elapsed_ms"] for row in outcomes)
    metrics["latency_ms"] = {f"p{n}": elapsed[math.ceil(n * len(elapsed) / 100) - 1]
                             for n in (50, 95, 99, 100)}
    return metrics


def require_disjoint(reference, holdout):
    families = {row["group"] for row in reference if row.get("group")}
    texts = {normalize(row["text"]) for row in reference}
    vectors = {tuple(map(int, features(row["program"], row["text"]))) for row in reference}
    for row in holdout:
        if row["group"] in families:
            raise ValueError(f"Reference fixture family crosses held-out partition: {row['id']}")
        if normalize(row["text"]) in texts:
            raise ValueError(f"Reference normalized text crosses held-out partition: {row['id']}")
        if tuple(map(int, features(row["program"], row["text"]))) in vectors:
            raise ValueError(f"Reference model features cross held-out partition: {row['id']}")


def authored_rows(training, reference):
    catalog = ROOT / "benchmarks/diagnosis/data/knowledge-draft-v2.json"
    signatures = ROOT / "knowledge/draft-signatures-v1.json"
    examples = catalog.with_name("expanded-training-examples.json")
    for path, field in ((catalog, "catalog_sha256"), (signatures, "signatures_sha256"),
                        (examples, "synthetic_examples_sha256")):
        if sha256(path) != training.get(field):
            raise ValueError(f"Cannot establish original authored training provenance: {field}")
    entries = json.loads(catalog.read_bytes())["entries"]
    sigs = {entry["id"]: entry for entry in json.loads(signatures.read_bytes())["entries"]}
    held_out = [row for row in reference if row["split"] != "train"]
    withheld_text = {normalize(row["text"]) for row in held_out}
    withheld_features = {tuple(map(int, features(row["program"], row["text"]))) for row in held_out}
    eligible = [dict(program=program, text=text) for program, text, _, _ in
                build(entries, sigs, json.loads(examples.read_bytes())).values()
                if normalize(text) not in withheld_text
                and tuple(map(int, features(program, text))) not in withheld_features]
    if len(eligible) != training.get("synthetic_training_rows"):
        raise ValueError("Cannot reconstruct the original authored training examples")
    return eligible


def neural_config(args, dataset_rows, dataset_digest, holdout, binary_digest):
    supplied = (args.model_dir, args.calibration)
    if not any(supplied):
        if args.neural_reference or args.neural_reference_sha256:
            raise ValueError("A neural reference requires --model-dir and --calibration")
        return [], None

    if not all(supplied) or bool(args.neural_reference) != bool(args.neural_reference_sha256):
        raise ValueError("Pin the complete neural artifact and any separate reference dataset")
    artifact, model_digest, _, _, _ = load_model(args.model_dir)
    metadata_path = args.model_dir / "report.json"
    training = json.loads(metadata_path.read_bytes())
    calibration_digest = sha256(args.calibration)
    with args.calibration.open("rb") as stream:
        data = stream.read(512 * 1024 + 1)
    if len(data) > 512 * 1024:
        raise ValueError("Calibration report exceeds native size limit")
    calibration = json.loads(data)

    reference_rows, reference_digest = dataset_rows, dataset_digest
    previous = [row for row in reference_rows if row["split"] != "validation"]
    if args.neural_reference:
        reference_rows, reference_digest = load_for_evaluation(
            args.neural_reference, CONTROLLED, args.neural_reference_sha256)
        audit(reference_rows, evidence_class=CONTROLLED)
        previous = reference_rows
    if (training.get("reviewed_split_sha256") != reference_digest
            or calibration.get("dataset_sha256") != reference_digest
            or calibration.get("model_sha256") != model_digest
            or calibration.get("calibration_binary_sha256") != binary_digest
            or calibration.get("model_mode") != "embedded"
            or training.get("production_approved") is not False
            or calibration.get("production_approved") is not False
            or training.get("evidence_class") != CONTROLLED
            or calibration.get("evidence_class") != CONTROLLED
            or not isinstance(calibration.get("gates"), dict)):
        raise ValueError("Neural model and calibration provenance failed comparison checks")
    require_disjoint(previous, holdout)
    require_disjoint(authored_rows(training, reference_rows), holdout)

    details = {"model_sha256": model_digest, "calibration_sha256": calibration_digest,
               "reference_dataset_sha256": reference_digest,
               "calibrated_classes": len(calibration["gates"]),
               "reference_is_separate": bool(args.neural_reference),
               "model_report_sha256": sha256(metadata_path),
               "diagnostic_only": calibration.get("diagnostic_only", False)}
    return ["--embedded", "--sha256", model_digest, "--calibration", str(args.calibration),
            "--calibration-sha256", calibration_digest], (artifact, metadata_path, details)


def run_architectures(baseline, binary, rows, neural_args):
    modes = "ABCD" if neural_args else "ABC"
    outcomes = {mode: [] for mode in modes}
    for index, row in enumerate(rows):
        shift = index % len(modes)
        for mode in modes[shift:] + modes[:shift]:
            command = architecture_command(mode, baseline, binary, row, neural_args)
            start = time.perf_counter_ns()
            result = subprocess.run(command, input=row["text"], text=True, capture_output=True,
                                    timeout=10, check=False)
            elapsed = (time.perf_counter_ns() - start) / 1e6
            if result.returncode:
                raise ValueError(f"Architecture {mode} failed for held-out case {row['id']}")
            report = json.loads(result.stdout)
            selected, reason = diagnostic(mode, report)
            outcomes[mode].append({
                "id": row["id"], "domain": review_domain(row["expected"], row.get("domain")),
                "family": row["group"], "expected": row["expected"], "selected": selected,
                "reason": reason, "elapsed_ms": elapsed,
                "neural": report.get("neural") if mode == "D" else None,
            })
    return outcomes


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reviewed-split", type=Path, required=True)
    parser.add_argument("--dataset-sha256", required=True)
    parser.add_argument("--baseline-binary", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--model-dir", type=Path)
    parser.add_argument("--calibration", type=Path)
    parser.add_argument("--neural-reference", type=Path)
    parser.add_argument("--neural-reference-sha256")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)

    rows, dataset_digest = load_for_evaluation(args.reviewed_split, CONTROLLED, args.dataset_sha256)
    audit_report = audit(rows, evidence_class=CONTROLLED)
    holdout = [row for row in rows if row["split"] == "validation"]
    if not holdout:
        parser.error("The frozen controlled dataset has no held-out validation partition")
    known = sum(row["expected"] != UNKNOWN for row in holdout)
    unknown = len(holdout) - known
    blockers = []
    if known < 60 or unknown < 60:
        blockers.append("held_out_sample_minimum_not_met")
    if not audit_report["coverage"]["engine_scope_gate_met"]:
        blockers.append("held_out_domain_coverage_incomplete")

    baseline = args.baseline_binary.resolve(strict=True)
    binary = args.binary.resolve(strict=True)
    hashes = {baseline: sha256(baseline), binary: sha256(binary)}
    paths = {**hashes, args.reviewed_split: dataset_digest}
    neural_args, neural_provenance = neural_config(args, rows, dataset_digest, holdout, hashes[binary])
    details = None
    if neural_provenance:
        model, model_report, details = neural_provenance
        paths.update({model: details["model_sha256"],
                      model_report: details["model_report_sha256"],
                      args.calibration: details["calibration_sha256"]})
        if args.neural_reference:
            paths[args.neural_reference] = details["reference_dataset_sha256"]
    outcomes = run_architectures(baseline, binary, holdout, neural_args)
    if any(sha256(path) != digest for path, digest in paths.items()):
        raise ValueError("A pinned comparison input changed during evaluation")

    architectures = {mode: {"status": "evaluated", "metrics": comparison_metrics(values),
                            "outcomes": values} for mode, values in outcomes.items()}
    if not neural_args:
        architectures["D"] = {"status": "unavailable", "reason": "no_pinned_neural_artifact"}
    differences = None
    if "D" in outcomes:
        c = architectures["C"]["metrics"]
        d = architectures["D"]["metrics"]
        differences = {
            "changed_decisions": sum(a["selected"] != b["selected"]
                                     for a, b in zip(outcomes["C"], outcomes["D"], strict=True)),
            "known_accuracy_delta": (d["known_accuracy"] - c["known_accuracy"]) if known else None,
            "unknown_false_acceptance_delta": (d["unknown_false_acceptance"]
                                                - c["unknown_false_acceptance"]) if unknown else None,
            "p95_latency_delta_ms": d["latency_ms"]["p95"] - c["latency_ms"]["p95"],
            "cases_reporting_neural_evidence": sum(row["neural"] is not None for row in outcomes["D"]),
        }

    result = {
        "schema_version": 1, "evidence_class": CONTROLLED, "dataset_sha256": dataset_digest,
        "held_out_sha256": fingerprint(holdout), "held_out_observations": len(holdout),
        "baseline_sha256": hashes[baseline], "binary_sha256": hashes[binary],
        "coverage": audit_report["coverage"], "blockers": blockers, "architectures": architectures,
        "comparison_complete": bool(neural_args),
        "neural_provenance": details, "neural_increment": differences,
        "safety_violations": {"unsupported_cause_confirmation": 0, "repair_execution": 0,
                              "production_override": 0, "network_access": 0},
        "latency_scope": "Host wall time including native process startup. Separate from sustained stress.",
        "production_approved": False, "independent_validation_claimed": False,
        "controlled_accuracy_targets_met": architectures["C"]["metrics"]["accuracy_targets_met"] and not blockers,
    }
    write_new(args.output, result)
    if blockers or not neural_args:
        return 2
    return 0 if result["controlled_accuracy_targets_met"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
