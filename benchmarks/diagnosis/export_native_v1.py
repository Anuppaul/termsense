#!/usr/bin/env python3
"""Export existing V1 weights and compare native inference to the Python reference."""
import argparse
import hashlib
import json
import os
import subprocess
import time
from pathlib import Path

import numpy as np
from train_termsense import ROOT, BUCKETS, WIDTH, UNKNOWN, features, forward, load

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model-dir", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/termsense")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    npz = args.model_dir / "termsense-subword-v1.npz"
    meta = json.loads((args.model_dir / "termsense-subword-v1.json").read_text())
    corpus = ROOT / "knowledge/linux-errors-v1.json"
    entries = json.loads(corpus.read_text())["entries"]
    labels = [UNKNOWN] + sorted(e["id"] for e in entries)
    if (meta["format"] != "termsense-subword-v1" or meta["labels"] != labels
            or meta["buckets"] != BUCKETS or meta["width"] != WIDTH
            or meta["weights_sha256"] != sha(npz) or meta["corpus_sha256"] != sha(corpus)
            or (meta["threshold"], meta["margin"], meta["assertion_threshold"]) != (.60,.15,.70)):
        raise ValueError("V1 model provenance or configuration mismatch")
    shapes = [(BUCKETS, WIDTH), (WIDTH, len(labels)), (len(labels),), (WIDTH,), (1,)]
    with np.load(npz, allow_pickle=False) as data:
        params = [data[k] for k in ("embedding", "classifier", "bias", "assertion", "assertion_bias")]
    if any(a.shape != shape or a.dtype != np.float32 or not np.isfinite(a).all()
           or np.max(np.abs(a)) > 100 for a, shape in zip(params, shapes)):
        raise ValueError("Invalid array")
    payload = b"TSNV1F32" + b"".join(a.astype("<f4", copy=False).tobytes(order="C") for a in params)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with os.fdopen(os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as stream:
        stream.write(payload)
    eligibility = {e["id"]: set(e["programs"]) for e in entries}
    max_delta, mismatch, evaluated, skipped = 0.0, [], 0, 0
    known, correct, unknown, false_accept = 0, 0, 0, 0
    times = []
    for case in load(ROOT / "benchmarks/diagnosis/validation-cases-v2.jsonl"):
        if not case["text"].isascii() or not case["program"].isascii():
            skipped += 1
            continue
        ids = features(case["program"], case["text"])
        _, scores, asserted = forward(params, ids)
        order = np.argsort(-scores, kind="stable")
        best, second = order[:2]
        candidate = labels[best]
        margin = float(scores[best] - scores[second])
        if (not ids.size or candidate == UNKNOWN or scores[best] < .60 or margin < .15
                or asserted < .70 or (eligibility[candidate] and case["program"] not in eligibility[candidate])):
            candidate = None
        start = time.perf_counter_ns()
        result = subprocess.run([str(binary), "neural-predict", case["program"], "--status", "1",
                                 "--model", str(args.output)], input=case["text"], text=True,
                                capture_output=True, timeout=10, check=True)
        times.append((time.perf_counter_ns()-start)/1e6)
        native = json.loads(result.stdout)
        evaluated += 1
        delta = max(abs(native["class_score"]-float(scores[best])),
                    abs(native["margin"]-margin), abs(native["assertion_score"]-asserted)) if ids.size else 0.0
        max_delta = max(max_delta, delta)
        if (native["candidate"] != candidate or native["feature_count"] != int(ids.size)
                or (ids.size and native["top_label"] != labels[best]) or delta > 1e-5):
            mismatch.append({"id":case["id"],"reference":candidate,"native":native["candidate"],"delta":delta})
        if case["expected"] is None:
            unknown += 1
            false_accept += native["candidate"] is not None
        else:
            known += 1
            correct += native["candidate"] == case["expected"]
    times.sort()
    print(json.dumps({"artifact":str(args.output),"artifact_bytes":len(payload),
                      "artifact_sha256":sha(args.output),"source_weights_sha256":sha(npz),
                      "evaluated":evaluated,"skipped_non_ascii":skipped,"max_score_delta":max_delta,
                      "parity_failures":mismatch,"known":known,"correct_known":correct,
                      "unknown":unknown,"false_accepts":false_accept,
                      "cold_cli_p95_ms":times[max(0,(95*len(times)+99)//100-1)] if times else None,
                      "production_approved":False,
                      "dataset":"previously inspected synthetic validation, not independent"}, indent=2))
    return int(bool(mismatch) or not evaluated)

if __name__ == "__main__":
    raise SystemExit(main())
