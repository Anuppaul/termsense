#!/usr/bin/env python3
"""Training-only MiniLM teacher; compact TermSense student and matched control."""
import argparse
import hashlib
import json
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

import train_termsense_v2 as base

MODEL_SHA = "b941bf19f1f1283680f449fa6a7336bb5600bdcd5f84d10ddc5cd72218a0fd21"
TOKENIZER_SHA = "be50c3628f2bf5bb5e3a7f17b1f74611b2561a3a27eeab05e5aa30f411572037"


def teacher_targets(directory, entries, labels, rows):
    model = directory / "onnx/model_quint8_avx2.onnx"
    tokenizer_file = directory / "tokenizer.json"
    if base.digest(model) != MODEL_SHA or base.digest(tokenizer_file) != TOKENIZER_SHA:
        raise ValueError("Teacher artifact checksum mismatch")
    tokenizer = Tokenizer.from_file(str(tokenizer_file))
    tokenizer.enable_truncation(max_length=256)
    options = ort.SessionOptions()
    options.intra_op_num_threads = 2
    options.inter_op_num_threads = 1
    session = ort.InferenceSession(str(model), sess_options=options, providers=["CPUExecutionProvider"])
    names = {x.name for x in session.get_inputs()}
    if not {"input_ids", "attention_mask"} <= names or names - {"input_ids", "attention_mask", "token_type_ids"}:
        raise ValueError("Unexpected teacher input schema")

    def embed(text):
        item = tokenizer.encode(text)
        mask = np.array([item.attention_mask], dtype=np.int64)
        inputs = {"input_ids": np.array([item.ids], dtype=np.int64), "attention_mask": mask}
        if "token_type_ids" in names:
            inputs["token_type_ids"] = np.array([item.type_ids], dtype=np.int64)
        out = session.run(["last_hidden_state"], inputs)[0]
        if out.ndim != 3 or out.shape[:2] != mask.shape:
            raise ValueError("Unexpected teacher output shape")
        vector = (out * mask[..., None]).sum(axis=1)[0] / max(mask.sum(), 1)
        norm = np.linalg.norm(vector)
        if not np.isfinite(norm) or norm <= 0:
            raise ValueError("Invalid teacher embedding")
        return (vector / norm).astype(np.float32)

    index = [(e, np.stack([embed(t) for t in e["patterns"]]),
              np.stack([embed(t) for t in e["hypotheses"]])) for e in entries]
    targets = []
    agrees = count = 0
    cache = {}
    for program, text, label, assertion in rows:
        hard = np.zeros(len(labels), dtype=np.float32)
        hard[labels.index(label)] = 1
        # Never let teacher override an explicit unknown or non-event label.
        if label == base.UNKNOWN or assertion != 1:
            targets.append(hard)
            continue
        if text not in cache:
            cache[text] = embed(text)
        query = cache[text]
        scores = np.full(len(labels), -np.inf, dtype=np.float32)
        for entry, patterns, hypotheses in index:
            if entry["programs"] and program not in entry["programs"]:
                continue
            scores[labels.index(entry["id"])] = max(
                float(np.max(patterns @ query)), float(np.max(hypotheses @ query)) - .08)
        count += 1
        if int(np.argmax(scores)) == labels.index(label):
            agrees += 1
            soft = base.softmax(scores / .10)
            targets.append(.75 * hard + .25 * soft)
        else:
            targets.append(hard)
    return np.stack(targets), {"known_teacher_queries": count, "teacher_agreements": agrees,
                              "unique_training_text_embeddings": len(cache)}


def train(rows, labels, targets, epochs):
    rng = np.random.default_rng(base.SEED)
    width = base.WIDTH
    params = [
        rng.normal(0, .08, (base.BUCKETS, width)).astype(np.float32),
        rng.normal(0, .08, (width, len(labels))).astype(np.float32),
        np.zeros(len(labels), dtype=np.float32),
        rng.normal(0, .08, width).astype(np.float32),
        np.zeros(1, dtype=np.float32),
    ]
    prepared = [(base.features(p, t), labels.index(label), a) for p,t,label,a in rows]
    groups = [np.array([i for i, (_, target, _) in enumerate(prepared) if target == j])
              for j in range(len(labels))]
    if any(not len(g) for g in groups):
        raise ValueError("Missing training class")
    count = max(len(g) for g in groups[1:])
    m = [np.zeros_like(p) for p in params]
    v = [np.zeros_like(p) for p in params]
    step = 0
    losses = []
    for _ in range(epochs):
        sampled = np.concatenate([rng.choice(g, count, replace=len(g) < count) for g in groups])
        loss = 0.0
        for i in rng.permutation(sampled):
            ids, _, assertion = prepared[i]
            hidden, probs, asserted = base.forward(params, ids)
            target = .97 * targets[i] + .03 / len(labels)
            error = probs - target
            loss -= float(target @ np.log(np.maximum(probs, 1e-8)))
            ae = 0.0 if assertion is None else .5 * (asserted - assertion)
            dh = (params[1] @ error + params[3] * ae) * (1 - hidden**2)
            ge = np.zeros_like(params[0])
            if ids.size:
                ge[ids] = dh / ids.size
            grads = [ge, np.outer(hidden, error), error, hidden * ae, np.array([ae], dtype=np.float32)]
            step += 1
            for j, grad in enumerate(grads):
                m[j] *= .9
                m[j] += .1 * grad
                v[j] *= .999
                v[j] += .001 * grad * grad
                params[j] -= .003 * (m[j] / (1 - .9**step)) / (np.sqrt(v[j] / (1 - .999**step)) + 1e-8)
        losses.append(loss / len(sampled))
    return params, losses


def raw(params, labels, cases):
    known = [c for c in cases if c["expected"] is not None]
    hit = 0
    for c in known:
        _, probs, _ = base.forward(params, base.features(c["program"], c["text"]))
        hit += labels[int(np.argmax(probs))] == c["expected"]
    return hit / len(known)


def assess(params, labels, entries, calibration, validation):
    points = []
    for threshold in (.15, .25, .40, .50, .60, .70, .80, .90, .95):
        for margin in (.02, .05, .15, .25):
            for assertion in (.50, .70, .85):
                gates = (threshold, margin, assertion)
                r = base.evaluate(params, labels, entries, calibration, gates)
                points.append({"gates": gates, "accuracy": r["top1_accuracy"],
                               "false_acceptance": r["unknown_false_acceptance"],
                               "wrong_known_accepts": r["wrong_known_accepts"]})
    frontier = []
    for budget in (0, .125, .25, .5, 1):
        eligible = [p for p in points if p["false_acceptance"] <= budget and p["accuracy"] > 0]
        best = max(eligible, key=lambda p: (p["accuracy"], -p["wrong_known_accepts"],
                                            -p["false_acceptance"], p["gates"])) if eligible else None
        frontier.append({"budget": budget, "point": best})
    safe = [p for p in points if p["false_acceptance"] <= .05 and
            p["wrong_known_accepts"] == 0 and p["accuracy"] > 0]
    selected = max(safe, key=lambda p: (p["accuracy"], p["gates"])) if safe else None
    # Fixed reference is diagnostic only, never a safety-approved operating point.
    return {"raw_calibration_top1": raw(params, labels, calibration),
            "raw_validation_top1": raw(params, labels, validation),
            "calibration_frontier": frontier, "selected": selected,
            "target_feasible": bool(selected and selected["accuracy"] >= .90),
            "fixed_reference": base.evaluate(params, labels, entries, validation, (.60, .15, .70)),
            "selected_validation": base.evaluate(params, labels, entries, validation, selected["gates"]) if selected else None}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--teacher-dir", type=Path, required=True)
    parser.add_argument("--v2-dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--epochs", type=int, default=30)
    args = parser.parse_args()
    if not 1 <= args.epochs <= 100:
        parser.error("epochs must be between 1 and 100")
    root = base.ROOT
    corpus = root / "knowledge/linux-errors-v1.json"
    development = root / "benchmarks/diagnosis/semantic-cases-v1.jsonl"
    validation_path = root / "benchmarks/diagnosis/validation-cases-v2.jsonl"
    entries = json.loads(corpus.read_text())["entries"]
    labels = [base.UNKNOWN] + sorted(e["id"] for e in entries)
    dev = base.load(development)
    calibration = [c for c in dev if c["split"] == "calibration"]
    rows = base.build_training(entries, [c for c in dev if c["split"] != "calibration"])
    validation = base.load(validation_path)
    v2_file = args.v2_dir / "termsense-subword-v2.npz"
    v2_meta = json.loads((args.v2_dir / "termsense-subword-v2.json").read_text())
    if v2_meta["weights_sha256"] != base.digest(v2_file) or v2_meta["labels"] != labels:
        raise ValueError("V2 weight or label mismatch")
    keys = ("embedding", "classifier", "bias", "assertion", "assertion_bias")
    with np.load(v2_file, allow_pickle=False) as artifact:
        v2 = [artifact[k] for k in keys]
    start = time.perf_counter_ns()
    teacher, stats = teacher_targets(args.teacher_dir, entries, labels, rows)
    teacher_ms = (time.perf_counter_ns() - start) / 1e6
    hard = np.eye(len(labels), dtype=np.float32)[[labels.index(row[2]) for row in rows]]
    args.output.mkdir(parents=True, exist_ok=True)
    results = {}
    for name, target in (("control", hard), ("distilled", teacher)):
        start = time.perf_counter_ns()
        params, loss = train(rows, labels, target, args.epochs)
        train_ms = (time.perf_counter_ns() - start) / 1e6
        file = args.output / f"termsense-v3-{name}.npz"
        np.savez_compressed(file, **dict(zip(keys, params)))
        with np.load(file, allow_pickle=False) as saved:
            restored = [saved[k] for k in keys]
        if not all(np.array_equal(a,b) for a,b in zip(params, restored)):
            raise ValueError("Weight round-trip mismatch")
        report = assess(restored, labels, entries, calibration, validation)
        meta = {"format": "termsense-subword-v3", "variant": name, "labels": labels,
                "buckets": base.BUCKETS, "width": base.WIDTH, "seed": base.SEED,
                "epochs": args.epochs, "weights_sha256": base.digest(file),
                "corpus_sha256": base.digest(corpus), "development_sha256": base.digest(development),
                "selected": report["selected"], "teacher_sha256": MODEL_SHA if name == "distilled" else None}
        (args.output / f"termsense-v3-{name}.json").write_text(json.dumps(meta, indent=2) + "\n")
        results[name] = {"training_ms": train_ms, "classification_loss": loss,
                         "parameter_count": sum(p.size for p in params),
                         "weights_bytes": file.stat().st_size, "metadata": meta, **report}
    print(json.dumps({"training_rows": len(rows), "teacher_ms": teacher_ms, "teacher": stats,
                      "v2_audit": assess(v2, labels, entries, calibration, validation),
                      "validation_sha256": base.digest(validation_path), "v3": results,
                      "limitation": "Previously inspected synthetic data; no independent real-world validation"}, indent=2))


if __name__ == "__main__":
    main()
