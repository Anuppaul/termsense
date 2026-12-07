#!/usr/bin/env python3
"""Expanded experimental neural classifier; calibration and validation are disjoint.
No promotion or automatic approval. NumPy is development-only.
"""
import argparse
import hashlib
import json
import os
import time
from pathlib import Path

import numpy as np
import train_termsense as core
from class_support import class_support
from independent_dataset import (
    CONTROLLED, FIELD, add_evaluation_options, audit, load_for_evaluation, normalize,
    record_feature_partition, record_source_group, require_field_row,
)

ROOT = Path(__file__).resolve().parents[2]
UNKNOWN = "__unknown__"
SPLITS = ("train", "calibration", "validation")


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def key(program, text):
    return program, " ".join(text.lower().split())


def build(entries, signatures, examples=()):
    rows = {}
    conflicts = set()

    def add(program, text, label, assertion):
        k = key(program, text)
        if k in rows and rows[k][2] != label:
            conflicts.add(k)
        rows[k] = (program, text, label, assertion)

    def add_positive(program, message, label):
        add(program, message, label, 1)
        add(program, f"{program}: {message}", label, 1)
        add(program, f"error: {message}", label, 1)
        add(program, f"Example: {message}", UNKNOWN, 0)
        add(program, f"{message} was not observed", UNKNOWN, 0)
        add(program, f"Previously {message} was resolved", UNKNOWN, 0)

    for entry in entries:
        sig = signatures.get(entry["id"])
        if not sig:
            continue
        for program in entry["programs"]:
            for pattern in sig["patterns"]:
                message = " ".join([pattern, *[p for p in sig["requires"] if p not in pattern]])
                if any(p in message for p in sig["excludes"]):
                    continue
                add_positive(program, message, entry["id"])

    scopes = {entry["id"]: set(entry["programs"]) for entry in entries}
    for example in examples:
        program, message, label = (example[k] for k in ("program", "text", "label"))
        if program not in scopes.get(label, set()) or not message.strip() or not message.isascii():
            raise ValueError("Invalid synthetic training example")
        add_positive(program, message, label)
    return {k: r for k, r in rows.items() if k not in conflicts}


def reviewed(path, entries, *, evidence_class=FIELD, raw_rows=None):
    rows = {p: [] for p in SPLITS}
    groups = {}
    sources = {}
    seen = set()
    feature_partitions = {}
    scopes = {e["id"]: set(e["programs"]) for e in entries}
    if path is None and raw_rows is None:
        return rows
    if raw_rows is None:
        raw_rows = read_json(path)
    if evidence_class == CONTROLLED:
        audit(raw_rows, evidence_class=evidence_class)
    for r in raw_rows:
        p, text, label, split = (r[k] for k in ("program", "text", "expected", "split"))
        if evidence_class == FIELD:
            require_field_row(r)
            if r["review_state"] != "reviewed" or r["confirmed_cause"] is not False:
                raise ValueError("Invalid reviewed row")
        if (split not in SPLITS or type(r["exit_status"]) is not int or not 1 <= r["exit_status"] <= 128
                or not p.isascii() or not text.isascii() or not text.strip()
                or len(text) > 65536 or len(p) > 255
                or not isinstance(r["group"], str) or not r["group"]):
            raise ValueError("Invalid reviewed row")
        if not isinstance(label, str) or not label:
            raise ValueError("Explicit reviewed label required")
        if label != UNKNOWN and (label not in scopes or p not in scopes[label]):
            raise ValueError("Reviewed row outside model taxonomy or program scope")
        k = key(p, text)
        if k in seen:
            raise ValueError("Duplicate normalized reviewed observation")
        seen.add(k)
        if groups.setdefault(r["group"], split) != split:
            raise ValueError("Group leakage across splits")
        record_source_group(sources, r, split)
        if evidence_class == FIELD:
            record_feature_partition(feature_partitions, p, text, split)
        rows[split].append((p, text, label, 1 if label != UNKNOWN else None))
    return rows


def scores(params, labels, scopes, rows):
    results = []
    for p, text, label, _ in rows:
        ids = core.features(p, text)
        _, probs, asserted = core.forward(params, ids)
        order = np.argsort(-probs, kind="stable")
        best = int(order[0])
        predicted = labels[best]
        eligible = bool(ids.size and predicted != UNKNOWN and p in scopes.get(predicted, set()))
        results.append((label, predicted, float(probs[best]),
                        float(probs[best] - probs[order[1]]), asserted, eligible))
    return results


def measure(results, gate):
    known = sum(r[0] != UNKNOWN for r in results)
    unknown = len(results) - known
    correct = wrong = false_accept = 0
    for label, predicted, score, margin, assertion, eligible in results:
        accepted = eligible and gate is not None and all(
            x >= y for x, y in zip((score, margin, assertion), gate))
        correct += int(accepted and predicted == label and label != UNKNOWN)
        wrong += int(accepted and label != UNKNOWN and predicted != label)
        false_accept += int(accepted and label == UNKNOWN)
    return dict(known=known, unknown=unknown, correct=correct, wrong_known=wrong,
                false_accept=false_accept, known_abstain=known-correct-wrong,
                known_accuracy=correct/known if known else None,
                unknown_false_acceptance=false_accept/unknown if unknown else None)


def calibrate(results):
    # Insufficient independent negatives => abstain. Do not optimize on validation.
    if sum(r[0] == UNKNOWN for r in results) < 60 or sum(r[0] != UNKNOWN for r in results) < 60:
        return None
    best = None
    for a in (.60, .75, .85, .90, .95, .98):
        for b in (.15, .25, .40, .60):
            for c in (.70, .85, .95, .98):
                gate = (a, b, c)
                m = measure(results, gate)
                if m["wrong_known"] == 0 and m["unknown_false_acceptance"] <= .05 and m["correct"] > 0:
                    rank = (m["correct"], -m["false_accept"], a, b, c)
                    if best is None or rank > best[0]:
                        best = (rank, gate)
    return best[1] if best else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--reviewed-split", type=Path)
    parser.add_argument("--epochs", type=int, default=20)
    parser.add_argument("--diagnostic-only", action="store_true",
                        help="Allow an incomplete controlled admission dataset for diagnostics; no validation approval")
    add_evaluation_options(parser)
    args = parser.parse_args()
    if not 1 <= args.epochs <= 100:
        parser.error("epochs must be 1..100")
    if args.diagnostic_only and args.evidence_class != CONTROLLED:
        parser.error("--diagnostic-only requires --evidence-class controlled-execution")
    catalog = ROOT / "benchmarks/diagnosis/data/knowledge-draft-v2.json"
    entries = read_json(catalog)["entries"]
    signature_path = ROOT / "knowledge/draft-signatures-v1.json"
    sigs = {s["id"]: s for s in read_json(signature_path)["entries"]}
    labels = [UNKNOWN] + sorted(e["id"] for e in entries)
    if len(labels) != 123 or len(set(labels)) != 123:
        raise ValueError("Expected 122 unique taxonomy labels")
    scopes = {e["id"]: set(e["programs"]) for e in entries}
    if args.reviewed_split is None and (args.evidence_class == CONTROLLED or args.dataset_sha256 is not None):
        parser.error("Controlled execution and dataset pins require --reviewed-split")
    dataset_digest = None
    raw_rows = None
    if args.reviewed_split is not None:
        raw_rows, dataset_digest = load_for_evaluation(
            args.reviewed_split, args.evidence_class, args.dataset_sha256)
    splits = reviewed(args.reviewed_split, entries, evidence_class=args.evidence_class, raw_rows=raw_rows)
    if args.evidence_class == CONTROLLED and not splits["train"]:
        raise ValueError("Controlled execution requires an eligible training partition")
    support = class_support(raw_rows or [])
    if args.evidence_class == CONTROLLED and not args.diagnostic_only:
        if not support["has_calibratable_class"]:
            parser.error("No class has training and calibration support; inspect independent_dataset.py audit class_support. "
                         "Collect independent families sharing labels before training, or use --diagnostic-only "
                         "for an explicitly non-validating experiment.")
        ceiling = support["max_known_accuracy_from_class_support"]
        target = support["known_accuracy_target"]
        if ceiling is not None and ceiling < target:
            parser.error(f"Class support caps held-out known accuracy at {ceiling:.2%}, below the {target:.2%} target; "
                         "inspect independent_dataset.py audit class_support before training. "
                         "Use --diagnostic-only only for an explicitly non-validating experiment.")
    example_path = catalog.with_name("expanded-training-examples.json")
    examples = read_json(example_path)
    synthetic = build(entries, sigs, examples)
    holdout = {key(p,t) for split in ("calibration","validation") for p,t,_,_ in splits[split]}
    held_text = {normalize(t) for split in ("calibration", "validation") for _, t, _, _ in splits[split]}
    held_features = {tuple(int(i) for i in core.features(p,t))
                     for split in ("calibration","validation") for p,t,_,_ in splits[split]}
    train = {k:r for k,r in synthetic.items() if k not in holdout
             and (args.evidence_class != CONTROLLED or normalize(r[1]) not in held_text)
             and tuple(int(i) for i in core.features(*r[:2])) not in held_features}
    excluded_synthetic = len(synthetic) - len(train)
    for row in splits["train"]:
        train[key(*row[:2])] = row
    rows = list(train.values())
    if not rows:
        raise ValueError("No training rows after leakage filtering")
    start = time.monotonic()
    params = core.train(rows, labels, args.epochs)
    elapsed = time.monotonic()-start
    cal = scores(params, labels, scopes, splits["calibration"]) if args.evidence_class == FIELD else None
    gate = calibrate(cal) if cal is not None else None
    coverage = sorted({r[2] for r in rows if r[2] != UNKNOWN})
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    artifact = args.output / "expanded-v2.tsmodel"
    with os.fdopen(os.open(artifact, os.O_CREAT|os.O_EXCL|os.O_WRONLY, 0o600), "wb") as f:
        f.write(b"TSNV2F32")
        for param in params:
            if not np.isfinite(param).all() or np.max(np.abs(param)) > 100:
                raise ValueError("Invalid trained weight")
            f.write(np.asarray(param, dtype="<f4").tobytes(order="C"))
    metadata = dict(format="TSNV2F32", labels=labels, buckets=core.BUCKETS, width=core.WIDTH,
                    sha256=hashlib.sha256(artifact.read_bytes()).hexdigest(),
                    catalog_sha256=hashlib.sha256(catalog.read_bytes()).hexdigest(),
                    signatures_sha256=hashlib.sha256(signature_path.read_bytes()).hexdigest(),
                    synthetic_examples_sha256=hashlib.sha256(example_path.read_bytes()).hexdigest(),
                    parameter_count=sum(p.size for p in params), bytes=artifact.stat().st_size,
                    training_rows=len(rows), training_seconds=elapsed, epochs=args.epochs,
                    reviewed_split_sha256=dataset_digest, evidence_class=args.evidence_class,
                    class_support=support, diagnostic_only=args.diagnostic_only,
                    controlled_training_rows=len(splits["train"]) if args.evidence_class == CONTROLLED else 0,
                    synthetic_rows_excluded=excluded_synthetic,
                    synthetic_training_rows=len(rows)-len(splits["train"]), trained_labels=len(coverage),
                    unsupported_labels=sorted(set(labels[1:])-set(coverage)),
                    gate=gate, calibration=measure(cal,gate) if cal is not None else None, validation=None,
                    validation_deferred_to_native_runner=True,
                    production_approved=False, independent_validation_claimed=False,
                    limitation=("Controlled failures and Class A training examples establish no field accuracy claim."
                                if args.evidence_class == CONTROLLED else
                                "Draft signatures and authored synthetic examples; no runtime promotion or independent accuracy claim."))
    with os.fdopen(os.open(args.output/"report.json", os.O_CREAT|os.O_EXCL|os.O_WRONLY, 0o600),"w") as f:
        json.dump(metadata,f,indent=2)
    print(json.dumps(metadata,indent=2))


if __name__ == "__main__":
    main()
