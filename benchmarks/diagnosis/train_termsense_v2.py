#!/usr/bin/env python3
"""V2: balanced contextual subword classifier with development-only calibration.

Development experiment, not a production diagnostic or independent validation.
No pretrained model, network, or external ML runtime is required.
"""
import argparse
import hashlib
import json
import math
import re
import time
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
BUCKETS = 4096
WIDTH = 48
SEED = 20261201
UNKNOWN = "__unknown__"


def features(program, text):
    words = re.findall(r"[a-z0-9]+", text.lower()[:65536])[:512]
    if not words:
        return np.empty(0, dtype=np.int32)
    keys = {"p:" + program.lower()}
    keys.update("w:" + word for word in words)
    keys.update("b:" + a + "_" + b for a, b in zip(words, words[1:]))
    keys.update("t:" + "_".join(words[i:i+3]) for i in range(len(words)-2))
    keys.update("start:" + word for word in words[:3])
    keys.update("end:" + word for word in words[-3:])
    for word in words:
        word = "^" + word[:128] + "$"
        for n in (3, 4, 5):
            keys.update("c:" + word[i:i+n] for i in range(len(word)-n+1))
    return np.array(sorted({
        int.from_bytes(hashlib.blake2s(k.encode(), digest_size=4).digest(), "little") % BUCKETS
        for k in keys
    }), dtype=np.int32)


def load(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build_training(entries, development):
    rows = []
    for entry in entries:
        programs = entry["programs"] or ["bash", "cp", "cat", "tar"]
        for program in programs:
            for pattern in entry["patterns"]:
                for text in (pattern, f"{program}: error: {pattern}",
                             f"Execution failed: {pattern}", f"Failure encountered: {pattern}"):
                    rows.append((program, text, entry["id"], 1))
                for text in (
                    f"The manual describes {pattern} as a possible error.",
                    f"The previous {pattern} problem has been resolved.",
                    f"No {pattern} was observed during execution.",
                    f"A test prints the message {pattern} without failing.",
                    f"The report quotes {pattern} but the operation succeeded.",
                    f"Earlier logs contained {pattern}; the current run succeeded.",
                ):
                    rows.append((program, text, UNKNOWN, 0))
            for hypothesis in entry["hypotheses"]:
                rows.append((program, hypothesis, entry["id"], 1))
    # Only development training rows, never validation or calibration rows.
    for case in development:
        label = case["expected"] or UNKNOWN
        assertion = 1 if case["expected"] else None
        if case["kind"] == "negation_or_mention" and case["id"] != "unknown-24":
            assertion = 0
        if not case["text"].strip():
            assertion = 0
        rows.append((case["program"], case["text"], label, assertion))
    return list(dict.fromkeys(rows))


def softmax(logits):
    exp = np.exp(logits - np.max(logits))
    return exp / exp.sum()


def sigmoid(x):
    return float(1 / (1 + np.exp(-np.clip(x, -30, 30))))


def forward(params, ids):
    embedding, weights, bias, assertion_weights, assertion_bias = params
    pooled = embedding[ids].mean(axis=0) if ids.size else np.zeros(WIDTH, dtype=np.float32)
    hidden = np.tanh(pooled)
    return hidden, softmax(hidden @ weights + bias), sigmoid(hidden @ assertion_weights + assertion_bias[0])


def train(rows, labels, epochs):
    rng = np.random.default_rng(SEED)
    params = [
        rng.normal(0, .08, (BUCKETS, WIDTH)).astype(np.float32),
        rng.normal(0, .08, (WIDTH, len(labels))).astype(np.float32),
        np.zeros(len(labels), dtype=np.float32),
        rng.normal(0, .08, WIDTH).astype(np.float32),
        np.zeros(1, dtype=np.float32),
    ]
    prepared = [(features(p, t), labels.index(label), assertion) for p,t,label,assertion in rows]
    # Adam with sparse input gradients. Dense moment updates are intentional:
    # the prototype is small, and the optimizer is only used offline.
    m = [np.zeros_like(p) for p in params]
    v = [np.zeros_like(p) for p in params]
    step = 0
    for epoch in range(epochs):
        # Balance unknown and known classes, and avoid majority-class domination.
        groups = [[i for i, (_, target, _) in enumerate(prepared) if target == j]
                  for j in range(len(labels))]
        count = max(len(g) for g in groups[1:])
        sampled = np.concatenate([rng.choice(g, count, replace=len(g) < count) for g in groups])
        for i in rng.permutation(sampled):
            ids, target, assertion = prepared[i]
            hidden, probs, asserted = forward(params, ids)
            error = probs.copy()
            # Label smoothing limits extreme class logits.
            error -= .03 / len(labels)
            error[target] -= .97
            assertion_error = 0.0 if assertion is None else .5 * (asserted - assertion)
            dh = (params[1] @ error + params[3] * assertion_error) * (1 - hidden**2)
            grad_e = np.zeros_like(params[0])
            if ids.size:
                grad_e[ids] = dh / ids.size
            grads = [grad_e, np.outer(hidden, error), error,
                     hidden * assertion_error, np.array([assertion_error], dtype=np.float32)]
            step += 1
            lr = .003
            for j, grad in enumerate(grads):
                m[j] *= .9
                m[j] += .1 * grad
                v[j] *= .999
                v[j] += .001 * grad * grad
                params[j] -= lr * (m[j] / (1 - .9**step)) / (np.sqrt(v[j] / (1 - .999**step)) + 1e-8)
    return params


def evaluate(params, labels, entries, cases, gates):
    known = unknown = correct = false_accept = wrong = abstain = 0
    durations = []
    failures = []
    by_kind = {}
    eligibility = {entry["id"]: set(entry["programs"]) for entry in entries}
    for case in cases:
        start = time.perf_counter_ns()
        ids = features(case["program"], case["text"])
        _, probs, asserted = forward(params, ids)
        order = np.argsort(-probs, kind="stable")
        best = int(order[0])
        candidate = labels[best]
        # Fixed experimental gates, not calibrated on validation.
        if (not ids.size or candidate == UNKNOWN or probs[best] < gates[0]
                or probs[best] - probs[order[1]] < gates[1] or asserted < gates[2]
                or (eligibility[candidate] and case["program"] not in eligibility[candidate])):
            candidate = None
        durations.append((time.perf_counter_ns() - start) / 1e6)
        expected = case["expected"]
        if expected is None:
            unknown += 1
            false_accept += candidate is not None
        else:
            known += 1
            correct += candidate == expected
            wrong += candidate is not None and candidate != expected
            abstain += candidate is None
        counts = by_kind.setdefault(case["kind"], {"cases": 0, "correct": 0})
        counts["cases"] += 1
        counts["correct"] += candidate == expected
        if candidate != expected:
            failures.append({"id": case["id"], "expected": expected, "returned": candidate,
                             "class_score": float(probs[best]), "assertion_score": asserted})
    return {"cases": len(cases), "known": known, "unknown": unknown,
            "top1_accuracy": correct / known, "unknown_false_acceptance": false_accept / unknown,
            "wrong_known_accepts": wrong, "known_abstentions": abstain,
            "overall_decision_accuracy": (correct + unknown - false_accept) / len(cases),
            "warm_p50_ms": sorted(durations)[math.ceil(.5*len(durations))-1],
            "warm_p95_ms": sorted(durations)[math.ceil(.95*len(durations))-1],
            "by_kind": by_kind, "failures": failures}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--epochs", type=int, default=30)
    args = parser.parse_args()
    if not 1 <= args.epochs <= 100:
        parser.error("epochs must be between 1 and 100")
    corpus = ROOT / "knowledge/linux-errors-v1.json"
    development = ROOT / "benchmarks/diagnosis/semantic-cases-v1.jsonl"
    validation = ROOT / "benchmarks/diagnosis/validation-cases-v2.jsonl"
    entries = json.loads(corpus.read_text())["entries"]
    labels = [UNKNOWN] + sorted(e["id"] for e in entries)
    dev = load(development)
    rows = build_training(entries, [c for c in dev if c["split"] != "calibration"])
    calibration = [c for c in dev if c["split"] == "calibration"]
    start = time.perf_counter_ns()
    params = train(rows, labels, args.epochs)
    training_ms = (time.perf_counter_ns() - start) / 1e6
    # Select on calibration only, with a hard priority on wrong accepts.
    candidates = []
    for threshold in (.40, .50, .60, .70, .80, .90, .95, 1.01):
        for margin in (.05, .15, .25):
            for assertion in (.50, .70, .85):
                gates = (threshold, margin, assertion)
                report = evaluate(params, labels, entries, calibration, gates)
                candidates.append((report, gates))
    cal, gates = max(candidates, key=lambda item: (
        -item[0]["unknown_false_acceptance"], -item[0]["wrong_known_accepts"],
        item[0]["top1_accuracy"], item[1]))
    # Write the weights before evaluating validation. No pretrained parameters.
    args.output.mkdir(parents=True, exist_ok=True)
    artifact = args.output / "termsense-subword-v2.npz"
    np.savez_compressed(artifact, embedding=params[0], classifier=params[1],
                        bias=params[2], assertion=params[3], assertion_bias=params[4])
    metadata = {"format": "termsense-subword-v2", "labels": labels, "buckets": BUCKETS,
                "width": WIDTH, "seed": SEED, "epochs": args.epochs,
                "threshold": gates[0], "margin": gates[1], "assertion_threshold": gates[2],
                "weights_sha256": digest(artifact), "corpus_sha256": digest(corpus),
                "development_sha256": digest(development)}
    meta_path = args.output / "termsense-subword-v2.json"
    meta_path.write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    with np.load(artifact, allow_pickle=False) as saved:
        restored = [saved[k] for k in ("embedding", "classifier", "bias", "assertion", "assertion_bias")]
    if not all(np.array_equal(a,b) for a,b in zip(params,restored)):
        raise ValueError("Saved weight round-trip mismatch")
    print(json.dumps({
        "backend": "TermSense own randomly initialized subword neural network",
        "training_rows": len(rows), "parameter_count": sum(p.size for p in params),
        "training_ms": training_ms, "weights_bytes": artifact.stat().st_size,
        "metadata_bytes": meta_path.stat().st_size, "numpy_version": np.__version__,
        "configuration": metadata, "validation_sha256": digest(validation),
        "calibration": cal,
        "calibration_reject_all": cal["top1_accuracy"] == 0 and cal["unknown_false_acceptance"] == 0 and cal["wrong_known_accepts"] == 0,
        "report": evaluate(restored, labels, entries, load(validation), gates),
        "limitation": "Previously inspected synthetic development and validation data; not an independent test"
    }, indent=2))


if __name__ == "__main__":
    main()
