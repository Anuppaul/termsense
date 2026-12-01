#!/usr/bin/env python3
"""Offline CPU benchmark of a local quantized MiniLM ONNX model."""
import argparse
import hashlib
import json
import math
import resource
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parents[2]
MODEL_SHA = "b941bf19f1f1283680f449fa6a7336bb5600bdcd5f84d10ddc5cd72218a0fd21"


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def percentile(values, fraction):
    return sorted(values)[math.ceil(len(values) * fraction) - 1]


def metrics(rows, threshold, margin):
    known = [r for r in rows if r["expected"] is not None]
    unknown = [r for r in rows if r["expected"] is None]
    failures = []
    correct1 = correct3 = false_accept = answered = 0
    by_kind = {}
    for row in rows:
        ranked = row["ranked"]
        accepted = bool(ranked and ranked[0][1] >= threshold and (
            len(ranked) == 1 or ranked[0][1] - ranked[1][1] >= margin))
        ids = [item[0] for item in ranked[:3] if item[1] >= threshold] if accepted else []
        expected = row["expected"]
        answered += bool(ids)
        if expected is None:
            false_accept += bool(ids)
            correct = not ids
        else:
            correct = bool(ids and ids[0] == expected)
            correct1 += correct
            correct3 += expected in ids
        counts = by_kind.setdefault(row["kind"], {"cases": 0, "correct": 0})
        counts["cases"] += 1
        counts["correct"] += correct
        if not correct:
            failures.append({"id": row["id"], "expected": expected, "returned": ids,
                             "top_score": ranked[0][1] if ranked else None})
    return {"cases": len(rows), "known": len(known), "unknown": len(unknown),
            "top1_accuracy": correct1 / len(known), "top3_recall": correct3 / len(known),
            "unknown_false_acceptance": false_accept / len(unknown),
            "coverage": answered / len(rows), "by_kind": by_kind, "failures": failures}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model-dir", type=Path, required=True)
    parser.add_argument("--threads", type=int, default=2)
    args = parser.parse_args()
    if not 1 <= args.threads <= 32:
        parser.error("threads must be between 1 and 32")
    model = args.model_dir / "onnx/model_quint8_avx2.onnx"
    tokenizer_path = args.model_dir / "tokenizer.json"
    if sha(model) != MODEL_SHA:
        raise ValueError("Unexpected model SHA256; refusing to benchmark")
    data = ROOT / "benchmarks/diagnosis/semantic-cases-v1.jsonl"
    corpus_path = ROOT / "knowledge/linux-errors-v1.json"
    entries = json.loads(corpus_path.read_text())["entries"]
    cases = [json.loads(line) for line in data.read_text().splitlines() if line.strip()]
    start = time.perf_counter_ns()
    tokenizer = Tokenizer.from_file(str(tokenizer_path))
    tokenizer.enable_truncation(max_length=256)
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = args.threads
    opts.inter_op_num_threads = 1
    session = ort.InferenceSession(str(model), sess_options=opts, providers=["CPUExecutionProvider"])
    input_names = {item.name for item in session.get_inputs()}
    if not {"input_ids", "attention_mask"} <= input_names or input_names - {"input_ids", "attention_mask", "token_type_ids"}:
        raise ValueError("Unexpected model inputs")

    def embed(text):
        item = tokenizer.encode(text)
        mask = np.asarray([item.attention_mask], dtype=np.int64)
        inputs = {"input_ids": np.asarray([item.ids], dtype=np.int64), "attention_mask": mask}
        if "token_type_ids" in input_names:
            inputs["token_type_ids"] = np.asarray([item.type_ids], dtype=np.int64)
        output = session.run(["last_hidden_state"], inputs)[0]
        if output.ndim != 3 or output.shape[:2] != mask.shape:
            raise ValueError("Unexpected token embedding shape")
        pooled = (output * mask[..., None]).sum(axis=1)[0] / max(mask.sum(), 1)
        norm = np.linalg.norm(pooled)
        if not np.isfinite(norm) or norm <= 0:
            raise ValueError("Invalid embedding")
        return (pooled / norm).astype(np.float32)

    # Index only existing production knowledge. Never index benchmark examples.
    vectors = np.stack([embed(". ".join(e["patterns"] + e["hypotheses"])) for e in entries])
    startup_ms = (time.perf_counter_ns() - start) / 1e6
    embed("warmup diagnostic text")
    rows = {"calibration": [], "evaluation": []}
    latency = {"calibration": [], "evaluation": []}
    for case in cases:
        start = time.perf_counter_ns()
        ranked = []
        if case["text"].strip():
            scores = vectors @ embed(case["text"])
            for e, score in zip(entries, scores):
                if not e["programs"] or case["program"] in e["programs"]:
                    ranked.append((e["id"], float(score)))
            ranked.sort(key=lambda x: (-x[1], x[0]))
        latency[case["split"]].append((time.perf_counter_ns() - start) / 1e6)
        rows[case["split"]].append({**case, "ranked": ranked})
    # Select exclusively on calibration, prioritizing zero observed unknown accepts.
    best = None
    for threshold in [i / 100 for i in range(0, 101)] + [1.01]:
        for margin in [0, .02, .04, .06, .08, .10, .15, .20]:
            report = metrics(rows["calibration"], threshold, margin)
            key = (-report["unknown_false_acceptance"], report["top1_accuracy"],
                   report["top3_recall"], threshold, margin)
            if best is None or key > best[0]:
                best = (key, threshold, margin)
    _, threshold, margin = best
    reports = {}
    for split in rows:
        reports[split] = metrics(rows[split], threshold, margin)
        reports[split]["warm_p50_ms"] = percentile(latency[split], .5)
        reports[split]["warm_p95_ms"] = percentile(latency[split], .95)
    print(json.dumps({
        "backend": "MiniLM INT8 ONNX CPU", "threads": args.threads,
        "onnxruntime_version": ort.__version__, "numpy_version": np.__version__,
        "dataset_sha256": sha(data), "corpus_sha256": sha(corpus_path),
        "model_sha256": MODEL_SHA, "tokenizer_sha256": sha(tokenizer_path),
        "model_bytes": model.stat().st_size, "tokenizer_bytes": tokenizer_path.stat().st_size,
        "startup_and_index_ms": startup_ms, "peak_process_rss_kib": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
        "threshold": threshold, "margin": margin, "reports": reports,
        "dataset_limitation": "authored synthetic cases; not independent real-world validation"
    }, indent=2))


if __name__ == "__main__":
    main()
