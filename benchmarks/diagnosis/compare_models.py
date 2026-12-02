#!/usr/bin/env python3
"""Compare V1, expanded V2, and optional distilled V3 on the same fixtures.
Separately report shared taxonomy and expanded taxonomy; never tune on this set.
"""
import argparse
import hashlib
import json
import math
import statistics
import subprocess
import time
from collections import Counter
from pathlib import Path
import numpy as np
from evaluate_expanded import cases, load_model
from train_termsense import ROOT
from review_dataset import write_new
import train_termsense_v2 as subword_v3

def evaluate(rows, predict):
    count=Counter()
    times=[]
    failures=[]
    for row in rows:
        start=time.perf_counter_ns()
        candidate = predict(row)
        times.append((time.perf_counter_ns()-start)/1e6)
        expected=row["expected"]
        if expected:
            count["known"]+=1
            count["correct"]+=candidate==expected
            count["wrong"]+=candidate is not None and candidate!=expected
            count["abstain"]+=candidate is None
        else:
            count["unknown"]+=1
            count["false_accept"]+=candidate is not None
        if candidate!=expected: failures.append(row["id"])
    times.sort()
    return dict(counts=dict(count),known_accuracy=count["correct"]/count["known"] if count["known"] else None,
                unknown_false_acceptance=count["false_accept"]/count["unknown"] if count["unknown"] else None,
                p50_ms=statistics.median(times),p95_ms=times[math.ceil(.95*len(times))-1],
                failures=failures)

def native_predictor(binary, argv, expanded):
    def predict(row):
        args=[str(binary),argv[0],row["program"],"--status",str(row["status"]),*argv[1:]]
        if row["incomplete"]: args.append("--incomplete")
        data=json.loads(subprocess.run(args,input=row["text"],text=True,capture_output=True,
                                      check=True,timeout=10).stdout)
        if data["experimental"] is not True: raise ValueError("Isolation invariant")
        if expanded:
            if data["candidate"] is not None or data["consensus"]["production_approved"] is not False:
                raise ValueError("Expanded model isolation invariant")
            return data["consensus"]["experimental_candidate"]
        return data["candidate"]
    return predict

def v3_predictor(weights, corpus):
    metadata = json.loads(weights.with_suffix(".json").read_text())
    digest = subword_v3.digest(weights)
    entries = json.loads(corpus.read_text())["entries"]
    scopes = {entry["id"]: set(entry["programs"]) for entry in entries}
    labels = [subword_v3.UNKNOWN, *sorted(scopes)]
    if (metadata["format"] != "termsense-subword-v3"
            or metadata["variant"] != "distilled"
            or metadata["weights_sha256"] != digest
            or metadata["corpus_sha256"] != subword_v3.digest(corpus)
            or metadata["labels"] != labels):
        raise ValueError("V3 model provenance mismatch")
    width = subword_v3.WIDTH
    shapes = {
        "embedding": (subword_v3.BUCKETS, width),
        "classifier": (width, len(labels)),
        "bias": (len(labels),),
        "assertion": (width,),
        "assertion_bias": (1,),
    }
    with np.load(weights, allow_pickle=False) as artifact:
        params = [artifact[key] for key in shapes]
    if any(p.shape != shape or p.dtype != np.float32 or not np.isfinite(p).all()
           for p, shape in zip(params, shapes.values())):
        raise ValueError("Invalid V3 artifact weights")
    gates = metadata["selected"]["gates"]
    if len(gates) != 3 or any(not 0 <= gate <= 1 for gate in gates):
        raise ValueError("Invalid V3 calibration thresholds")

    def predict(row):
        if row["incomplete"] or not 1 <= row["status"] <= 128:
            return None
        ids = subword_v3.features(row["program"], row["text"])
        if not ids.size:
            return None
        _, probabilities, assertion = subword_v3.forward(params, ids)
        best, next_best = np.argsort(-probabilities, kind="stable")[:2]
        label = labels[best]
        scores = probabilities[best], probabilities[best] - probabilities[next_best], assertion
        allowed = label in scopes and (not scopes[label] or row["program"] in scopes[label])
        return label if allowed and all(score >= gate for score, gate in zip(scores, gates)) else None

    return predict, digest

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--v1",type=Path,required=True)
    p.add_argument("--v2-dir",type=Path,required=True)
    p.add_argument("--v3",type=Path,help="Distilled V3 NPZ with a matching JSON manifest")
    p.add_argument("--binary",type=Path,default=ROOT/"target/release/termsense")
    p.add_argument("--output",type=Path,required=True)
    a=p.parse_args()
    v2,digest,*_=load_model(a.v2_dir)
    corpus = ROOT / "knowledge/linux-errors-v1.json"
    labels={e["id"] for e in json.loads(corpus.read_text())["entries"]}
    all_rows=cases()
    shared=[r for r in all_rows if r["expected"] is None or r["expected"] in labels]
    predict_v1 = native_predictor(a.binary, ["neural-predict", "--model", str(a.v1)], False)
    predict_v2 = native_predictor(a.binary, ["neural-expanded", "--model", str(v2), "--sha256", digest], True)
    result=dict(dataset="previously_inspected_synthetic_not_independent",production_approved=False,
                v1_sha256=hashlib.sha256(a.v1.read_bytes()).hexdigest(),v2_sha256=digest,
                shared_cases=len(shared),expanded_cases=len(all_rows),
                timing=dict(v1="cold_cli", v2="cold_cli"),
                v1_shared=evaluate(shared, predict_v1),
                v2_shared=evaluate(shared, predict_v2),
                v2_expanded=evaluate(all_rows, predict_v2))
    if a.v3:
        predict_v3, result["v3_sha256"] = v3_predictor(a.v3, corpus)
        result["timing"]["v3"] = "warm_python_in_process"
        result["v3_shared"] = evaluate(shared, predict_v3)
    write_new(a.output,result)
    print(json.dumps(result,indent=2))
if __name__=="__main__": main()
