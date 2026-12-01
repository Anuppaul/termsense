#!/usr/bin/env python3
"""V4 experiment: angular prototype metric learning and independent assertion head.

Uses only existing authored development data; no pretrained inference dependency.
The previously inspected validation set is a regression comparison, not a blind test.
"""
import argparse
import json
import time
from pathlib import Path

import numpy as np

import train_termsense_v2 as base

DIM = 48
ASSERT_DIM = 16
EPS = 1e-8
SCALE = 12.0


def normalize(x):
    return x / np.maximum(np.linalg.norm(x, axis=-1, keepdims=True), EPS)


def matrix(rows):
    x = np.zeros((len(rows), base.BUCKETS), dtype=np.float32)
    for i, (program, text, _, _) in enumerate(rows):
        ids = base.features(program, text)
        if ids.size:
            x[i, ids] = 1 / np.sqrt(ids.size)
    return x


def adam(params):
    m = [np.zeros_like(p) for p in params]
    v = [np.zeros_like(p) for p in params]
    step = 0

    def update(grads):
        nonlocal step
        step += 1
        for p, g, a, b in zip(params, grads, m, v):
            a *= .9
            a += .1 * g
            b *= .999
            b += .001 * g * g
            p -= .003 * (a / (1 - .9**step)) / (np.sqrt(b / (1 - .999**step)) + EPS)
    return update


def norm_backward(raw, unit, grad):
    norm = np.maximum(np.linalg.norm(raw, axis=-1, keepdims=True), EPS)
    return (grad - unit * np.sum(unit * grad, axis=-1, keepdims=True)) / norm


def softmax_rows(logits):
    ex = np.exp(logits - logits.max(axis=1, keepdims=True))
    return ex / ex.sum(axis=1, keepdims=True)


def train(rows, labels, epochs):
    rng = np.random.default_rng(base.SEED)
    x = matrix(rows)
    y = np.array([labels.index(r[2]) for r in rows])
    a = np.array([-1 if r[3] is None else r[3] for r in rows], dtype=np.float32)
    semantic = rng.normal(0, .08, (base.BUCKETS, DIM)).astype(np.float32)
    prototypes = rng.normal(0, .08, (len(labels), DIM)).astype(np.float32)
    assertion = rng.normal(0, .08, (base.BUCKETS, ASSERT_DIM)).astype(np.float32)
    head = rng.normal(0, .08, ASSERT_DIM).astype(np.float32)
    bias = np.zeros(1, dtype=np.float32)
    update_sem = adam([semantic, prototypes])
    update_assert = adam([assertion, head, bias])
    groups = [np.flatnonzero(y == j) for j in range(len(labels))]
    agroups = [np.flatnonzero(a == j) for j in (0, 1)]
    if any(not len(g) for g in groups + agroups):
        raise ValueError("Training class missing")
    losses = []
    for _ in range(epochs):
        # Balanced angular classification: each sample is attracted to its
        # learned class prototype and contrasted against all other prototypes.
        # Unknown is heterogeneous; treat it as a competing class, not a cause.
        count = max(len(g) for g in groups[1:])
        indices = np.concatenate([rng.choice(g, count, replace=len(g)<count) for g in groups])
        rng.shuffle(indices)
        sloss = aloss = 0.0
        for start in range(0, len(indices), 64):
            idx = indices[start:start+64]
            xb = x[idx]
            h = np.tanh(xb @ semantic)
            z = normalize(h)
            p = normalize(prototypes)
            logits = SCALE * (z @ p.T)
            probs = softmax_rows(logits)
            sloss -= float(np.log(np.maximum(probs[np.arange(len(idx)), y[idx]], EPS)).sum())
            error = probs.copy()
            error[np.arange(len(idx)), y[idx]] -= 1
            error *= SCALE / len(idx)
            gh = norm_backward(h, z, error @ p) * (1-h*h)
            gp = norm_backward(prototypes, p, error.T @ z)
            update_sem([xb.T @ gh, gp])
        # Independent assertion representation and optimizer.
        acount = min(512, max(len(g) for g in agroups))
        ai = np.concatenate([rng.choice(g, acount, replace=len(g)<acount) for g in agroups])
        rng.shuffle(ai)
        for start in range(0, len(ai), 64):
            idx = ai[start:start+64]
            xb = x[idx]
            h = np.tanh(xb @ assertion)
            prob = 1 / (1 + np.exp(-np.clip(h @ head + bias[0], -30, 30)))
            aloss -= float((a[idx]*np.log(np.maximum(prob, EPS)) +
                            (1-a[idx])*np.log(np.maximum(1-prob, EPS))).sum())
            err = (prob-a[idx])/len(idx)
            gh = err[:,None]*head[None,:]*(1-h*h)
            update_assert([xb.T @ gh, h.T @ err, np.array([err.sum()], dtype=np.float32)])
        losses.append({"angular_class_loss": sloss/len(indices),
                       "assertion_loss": aloss/len(ai)})
    return [semantic, prototypes, assertion, head, bias], losses


def predict(params, labels, entries, cases):
    sem, proto, assertion, head, bias = params
    p = normalize(proto)
    allowed = {e["id"]: set(e["programs"]) for e in entries}
    rows = []
    for c in cases:
        start = time.perf_counter_ns()
        ids = base.features(c["program"], c["text"])
        factor = np.sqrt(len(ids)) if len(ids) else 1
        h = np.tanh(sem[ids].sum(axis=0)/factor)
        z = normalize(h)
        scores = p @ z
        ah = np.tanh(assertion[ids].sum(axis=0)/factor)
        asserted = base.sigmoid(ah @ head + bias[0])
        # Filter known candidates by program, retaining unknown as competitor.
        eligible = [j for j, label in enumerate(labels) if label == base.UNKNOWN
                    or not allowed[label] or c["program"] in allowed[label]]
        order = sorted(eligible, key=lambda j: (-float(scores[j]), j))
        best = order[0]
        margin = float(scores[best] - scores[order[1]]) if len(order)>1 else 0.0
        elapsed = (time.perf_counter_ns()-start)/1e6
        rows.append({**c, "candidate": labels[best] if ids.size else base.UNKNOWN,
                     "score": float(scores[best]), "margin": margin,
                     "assertion": asserted, "ms": elapsed})
    return rows


def report(rows, gates):
    known = sum(r["expected"] is not None for r in rows)
    unknown = len(rows)-known
    correct = false_accept = wrong = abstain = 0
    failures = []
    kinds = {}
    for r in rows:
        candidate = r["candidate"]
        if (candidate == base.UNKNOWN or r["score"] < gates[0] or
                r["margin"] < gates[1] or r["assertion"] < gates[2]):
            candidate = None
        expected = r["expected"]
        if expected is None:
            false_accept += candidate is not None
        else:
            correct += candidate == expected
            wrong += candidate is not None and candidate != expected
            abstain += candidate is None
        group = kinds.setdefault(r["kind"], {"cases": 0, "correct": 0})
        group["cases"] += 1
        group["correct"] += candidate == expected
        if candidate != expected:
            failures.append({"id": r["id"], "expected": expected, "returned": candidate,
                             "raw_candidate": r["candidate"], "score": r["score"],
                             "margin": r["margin"], "assertion": r["assertion"]})
    return {"known": known, "unknown": unknown, "top1_accuracy": correct/known,
            "unknown_false_acceptance": false_accept/unknown, "wrong_known_accepts": wrong,
            "known_abstentions": abstain, "overall_decision_accuracy": (correct+unknown-false_accept)/len(rows),
            "raw_top1": sum(r["candidate"]==r["expected"] for r in rows if r["expected"] is not None)/known,
            "warm_p95_ms": float(np.quantile([r["ms"] for r in rows], .95)),
            "by_kind": kinds, "failures": failures}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--epochs", type=int, default=30)
    args = parser.parse_args()
    if not 1 <= args.epochs <= 100:
        parser.error("epochs must be between 1 and 100")
    root = base.ROOT
    corpus = root / "knowledge/linux-errors-v1.json"
    dev_path = root / "benchmarks/diagnosis/semantic-cases-v1.jsonl"
    val_path = root / "benchmarks/diagnosis/validation-cases-v2.jsonl"
    entries = json.loads(corpus.read_text())["entries"]
    labels = [base.UNKNOWN]+sorted(e["id"] for e in entries)
    dev = base.load(dev_path)
    rows = base.build_training(entries, [c for c in dev if c["split"] != "calibration"])
    start = time.perf_counter_ns()
    params, losses = train(rows, labels, args.epochs)
    training_ms = (time.perf_counter_ns()-start)/1e6
    cal = predict(params, labels, entries, [c for c in dev if c["split"] == "calibration"])
    points = []
    for score in (-.2, 0, .2, .4, .6, .8, .9):
        for margin in (0, .02, .05, .10, .20):
            for asserted in (.5, .7, .85):
                gates = (score, margin, asserted)
                r = report(cal, gates)
                points.append({"gates": gates, "accuracy": r["top1_accuracy"],
                               "false_acceptance": r["unknown_false_acceptance"],
                               "wrong_known_accepts": r["wrong_known_accepts"]})
    frontier = []
    for budget in (0, .125, .25, .5, 1):
        candidates = [p for p in points if p["false_acceptance"] <= budget and p["accuracy"]>0]
        best = max(candidates, key=lambda p: (p["accuracy"], -p["wrong_known_accepts"],
                                              -p["false_acceptance"], p["gates"])) if candidates else None
        frontier.append({"budget": budget, "point": best})
    safe = [p for p in points if p["false_acceptance"] <= .05 and p["wrong_known_accepts"]==0 and p["accuracy"]>0]
    selected = max(safe, key=lambda p: (p["accuracy"], p["gates"])) if safe else None
    args.output.mkdir(parents=True, exist_ok=True)
    artifact = args.output / "termsense-v4.npz"
    keys = ("semantic", "prototypes", "assertion", "assertion_head", "assertion_bias")
    np.savez_compressed(artifact, **dict(zip(keys, params)))
    with np.load(artifact, allow_pickle=False) as saved:
        restored = [saved[k] for k in keys]
    if not all(np.array_equal(a,b) for a,b in zip(params,restored)):
        raise ValueError("Weight round-trip mismatch")
    meta = {"format": "termsense-angular-v4", "labels": labels, "buckets": base.BUCKETS,
            "semantic_dim": DIM, "assertion_dim": ASSERT_DIM, "scale": SCALE,
            "seed": base.SEED, "epochs": args.epochs, "selected": selected,
            "weights_sha256": base.digest(artifact), "corpus_sha256": base.digest(corpus),
            "development_sha256": base.digest(dev_path)}
    (args.output / "termsense-v4.json").write_text(json.dumps(meta, indent=2)+"\n")
    val = predict(restored, labels, entries, base.load(val_path))
    print(json.dumps({"training_rows": len(rows), "parameter_count": sum(p.size for p in params),
                      "training_ms": training_ms, "weights_bytes": artifact.stat().st_size,
                      "losses": losses, "metadata": meta, "calibration_frontier": frontier,
                      "target_feasible": bool(selected and selected["accuracy"]>=.9),
                      "fixed_reference": report(val, (.4,.05,.7)),
                      "selected_validation": report(val, selected["gates"]) if selected else None,
                      "validation_sha256": base.digest(val_path),
                      "limitation": "Authored, previously inspected validation data; not a blind test."}, indent=2))


if __name__ == "__main__":
    main()
