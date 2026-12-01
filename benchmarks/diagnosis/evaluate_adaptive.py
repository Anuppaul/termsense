#!/usr/bin/env python3
"""V3 experimental contrastive evidence gate; previously seen development dataset."""
import argparse
import hashlib
import json
import math
import resource
import re
from importlib.metadata import version
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parents[2]
TOKENIZER_SHA = "be50c3628f2bf5bb5e3a7f17b1f74611b2561a3a27eeab05e5aa30f411572037"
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
    parser.add_argument("--mode", choices=["multivector", "hybrid"], default="hybrid")
    parser.add_argument("--encoder", choices=["minilm", "bge"], required=True)
    parser.add_argument("--negative-gate", action="store_true")
    parser.add_argument("--query-prefix", action="store_true", help="BGE retrieval instruction experiment")
    args = parser.parse_args()
    if not 1 <= args.threads <= 32:
        parser.error("threads must be between 1 and 32")
    is_bge = args.encoder == "bge"
    if args.query_prefix and not is_bge:
        parser.error("--query-prefix is only supported for BGE")
    model = args.model_dir / ("onnx/model_int8.onnx" if is_bge else "onnx/model_quint8_avx2.onnx")
    expected_sha = "bf64d05457cb391fa88d045faf5927a15ea36d96228ddf23ea970087afdc1197" if is_bge else MODEL_SHA
    tokenizer_path = args.model_dir / "tokenizer.json"
    if sha(model) != expected_sha:
        raise ValueError("Unexpected model SHA256; refusing to benchmark")
    if sha(tokenizer_path) != ("d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66" if is_bge else TOKENIZER_SHA):
        raise ValueError("Unexpected tokenizer SHA256")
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
        pooled = output[0, 0] if is_bge else (output * mask[..., None]).sum(axis=1)[0] / max(mask.sum(), 1)
        norm = np.linalg.norm(pooled)
        if not np.isfinite(norm) or norm <= 0:
            raise ValueError("Invalid embedding")
        return (pooled / norm).astype(np.float32)

    # Use only the frozen production corpus; no benchmark examples in the index.
    index = []
    for entry in entries:
        patterns = np.stack([embed(p) for p in entry["patterns"]])
        hypotheses = np.stack([embed(h) for h in entry["hypotheses"]])
        index.append((entry, patterns, hypotheses))
    index_bytes = sum(p.nbytes + h.nbytes for _, p, h in index)
    # Authored contrastive prototypes, NOT an independent training corpus.
    # Deliberately broad alternatives; never use evaluation labels at inference.
    negatives = [
        ("archive_integrity", "Truncated archive or corrupt compressed input"),
        ("tls_validation", "TLS peer identity or certificate trust validation failed"),
        ("repository_state", "Working directory is not a version control repository"),
        ("package_lock", "Another process holds the package database lock"),
        ("syntax", "Parser rejected malformed language syntax"),
        ("type_error", "Runtime value has an incompatible type or missing property"),
        ("registry_access", "Remote image registry authentication or authorization failed"),
        ("service_disabled", "Service startup prohibited because the unit is masked"),
        ("linker", "Linker could not resolve a required symbol"),
        ("host_identity", "Remote SSH host identity verification failed"),
        ("http_status", "HTTP server returned an unsuccessful response status"),
        ("dependency_conflict", "Dependency version constraints cannot be satisfied together"),
        ("merge_conflict", "Version control histories cannot be reconciled"),
        ("argument_error", "Command line option or argument is invalid"),
        ("repository_metadata", "Package repository metadata is missing or invalid"),
        ("success", "Command finished normally with no failure"),
        ("documentation", "Reference documentation describes a hypothetical error"),
        ("input_data", "Input value cannot be converted to the required format"),
    ]
    negative_vectors = np.stack([embed(description) for _, description in negatives])
    index_bytes += negative_vectors.nbytes
    startup_ms = (time.perf_counter_ns() - start) / 1e6
    embed("warmup diagnostic text")
    rows = {"calibration": [], "evaluation": []}
    latency = {"calibration": [], "evaluation": []}
    paths = {"lexical": 0, "semantic": 0, "abstain": 0}

    def tokens(text):
        return re.findall(r"[a-z0-9]+", text.lower())

    def exact_matches(case, eligible):
        words = tokens(case["text"])
        matches = []
        for entry, _, _ in eligible:
            for pattern in entry["patterns"]:
                needle = tokens(pattern)
                if needle and any(words[i:i + len(needle)] == needle
                                  for i in range(len(words) - len(needle) + 1)):
                    matches.append(entry["id"])
                    break
        return sorted(set(matches))

    # Conservative mention heuristic, not a general negation model.
    mention = re.compile(
        r"\b(?:documentation|tutorial|example error)\s*:|"
        r"\b(?:not observed|not reported|no exception occurred|"
        r"did not occur|never occurred|for illustration only)\b", re.I)
    for case in cases:
        start = time.perf_counter_ns()
        ranked = []
        negative_score = None
        route = "abstain"
        eligible = [(e, p, h) for e, p, h in index
                    if not e["programs"] or case["program"] in e["programs"]]
        if not case["text"].strip() or (args.mode == "hybrid" and mention.search(case["text"])):
            paths["abstain"] += 1
        else:
            exact = exact_matches(case, eligible) if args.mode == "hybrid" else []
            if len(exact) == 1:
                # Dedicated exact route: score above cosine range, not a probability.
                ranked = [(exact[0], 2.0)]
                paths["lexical"] += 1
                route = "lexical"
            elif len(exact) > 1:
                paths["abstain"] += 1
            else:
                prefix = "Represent this sentence for searching relevant passages: " if args.query_prefix else ""
                query = embed(prefix + case["text"])
                negative_score = float(np.max(negative_vectors @ query))
                route = "semantic"
                for entry, patterns, hypotheses in eligible:
                    symptom = float(np.max(patterns @ query))
                    hypothesis = float(np.max(hypotheses @ query))
                    # Hypothesis similarity is weaker evidence than a symptom.
                    score = max(symptom, hypothesis - 0.08)
                    ranked.append((entry["id"], score))
                ranked.sort(key=lambda x: (-x[1], x[0]))
                paths["semantic"] += 1
        latency[case["split"]].append((time.perf_counter_ns() - start) / 1e6)
        rows[case["split"]].append({**case, "ranked": ranked, "route": route,
                                     "negative_score": negative_score})
    def gated(samples, delta):
        result = []
        for row in samples:
            ranked = row["ranked"]
            negative = row["negative_score"]
            if (args.negative_gate and row["route"] == "semantic" and ranked
                    and negative is not None and ranked[0][1] - negative < delta):
                ranked = []
            result.append({**row, "ranked": ranked})
        return result

    # Sweep calibration only. Preserve a no-gate control and report feasibility.
    points = []
    deltas = [-0.10, -0.05, 0.0, 0.02, 0.05, 0.10] if args.negative_gate else [0.0]
    for delta in deltas:
        samples = gated(rows["calibration"], delta)
        for threshold in [i / 100 for i in range(101)] + [1.01]:
            for margin in [0, .02, .04, .06, .08, .10, .15, .20]:
                report = metrics(samples, threshold, margin)
                points.append({"threshold": threshold, "margin": margin, "delta": delta,
                               "accuracy": report["top1_accuracy"],
                               "false_acceptance": report["unknown_false_acceptance"],
                               "coverage": report["coverage"]})
    def order(p):
        return (-p["false_acceptance"], p["accuracy"], p["threshold"], p["margin"], p["delta"])
    selected = max(points, key=order)
    threshold, margin, delta = selected["threshold"], selected["margin"], selected["delta"]
    frontier = []
    for budget in [0, .125, .25, .5, 1.0]:
        best = max((p for p in points if p["false_acceptance"] <= budget),
                   key=lambda p: (p["accuracy"], *order(p)))
        frontier.append({"false_acceptance_budget": budget, **best})
    raw_top1 = {}
    reports = {}
    for split, samples in rows.items():
        known = [r for r in samples if r["expected"] is not None]
        raw_top1[split] = sum(bool(r["ranked"] and r["ranked"][0][0] == r["expected"])
                             for r in known) / len(known)
        filtered = gated(samples, delta)
        reports[split] = metrics(filtered, threshold, margin)
        reports[split]["negative_gate_rejections"] = sum(
            bool(before["ranked"]) and not after["ranked"]
            for before, after in zip(samples, filtered))
        reports[split]["warm_p50_ms"] = percentile(latency[split], .5)
        reports[split]["warm_p95_ms"] = percentile(latency[split], .95)
    print(json.dumps({
        "backend": args.encoder + " INT8 ONNX CPU " + args.mode,
        "query_prefix": args.query_prefix,
        "negative_gate": args.negative_gate, "negative_delta": delta,
        "negative_prototype_count": len(negatives),
        "negative_prototypes_sha256": hashlib.sha256(json.dumps(negatives).encode()).hexdigest(),
        "calibration_frontier": frontier,
        "raw_top1_before_threshold": raw_top1,
        "calibration_reject_all": selected["coverage"] == 0,
        "calibration_target_feasible": any(p["accuracy"] >= .90 and p["false_acceptance"] <= .05 for p in points), "threads": args.threads,
        "tokenizers_version": version("tokenizers"), "index_bytes": index_bytes,
        "routing_counts": paths,
        "onnxruntime_version": ort.__version__, "numpy_version": np.__version__,
        "dataset_sha256": sha(data), "corpus_sha256": sha(corpus_path),
        "model_sha256": expected_sha, "tokenizer_sha256": sha(tokenizer_path),
        "model_bytes": model.stat().st_size, "tokenizer_bytes": tokenizer_path.stat().st_size,
        "startup_and_index_ms": startup_ms, "peak_process_rss_kib": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
        "threshold": threshold, "margin": margin, "reports": reports,
        "dataset_limitation": "Previously inspected authored cases and informed negative prototypes; development comparison only, not independent validation"
    }, indent=2))


if __name__ == "__main__":
    main()
