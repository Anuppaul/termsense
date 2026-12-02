#!/usr/bin/env python3
"""Experimental centroid OOD rejection and per-class calibration.
Centroids use training observations only; thresholds use calibration only.
Held-out scores are produced by validate_reviewed.py. No production approval.
"""
import argparse
import hashlib
import json
import subprocess
from collections import Counter, defaultdict
from pathlib import Path
import numpy as np
import train_termsense as core
from train_expanded import reviewed, UNKNOWN
from independent_dataset import audit, load
from evaluate_expanded import load_model
from review_dataset import write_new

def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()

def unit(v):
    n=float(np.linalg.norm(v))
    return v/n if n>1e-12 else None

def centroids(params, rows):
    groups=defaultdict(list)
    for p,t,label,_ in rows:
        if label==UNKNOWN: continue
        ids=core.features(p,t)
        if not ids.size: continue
        h,_,_=core.forward(params,ids)
        v=unit(h)
        if v is not None: groups[label].append(v)
    result={}
    for label,vectors in groups.items():
        if len(vectors)<3: continue
        v=unit(np.mean(vectors,axis=0))
        if v is not None: result[label]=v
    return result

def observations(params, centers, rows, binary, model, digest):
    result = []
    for row in rows:
        if row["split"] != "calibration":
            raise ValueError("Only calibration observations may be scored")
        program, text = row["program"], row["text"]
        command = [
            str(binary), "neural-expanded", program, "--status", str(row["exit_status"]),
            "--model", str(model), "--sha256", digest,
        ]
        process = subprocess.run(command, input=text, text=True, capture_output=True, timeout=10)
        if process.returncode:
            raise ValueError("Native consensus failed for a calibration observation")
        native = json.loads(process.stdout)
        label = native["top_label"] or UNKNOWN
        decision = native["consensus"]
        candidate = decision["experimental_candidate"]
        if (native["experimental"] is not True or native["candidate"] is not None
                or decision["production_approved"] is not False
                or (candidate is not None and (candidate == UNKNOWN or candidate != label))):
            raise ValueError("Native candidate isolation invariant violated")
        center = centers.get(candidate)
        vector = None
        if center is not None:
            embedding, _, _ = core.forward(params, core.features(program, text))
            vector = unit(embedding)
        similarity = float(np.clip(np.dot(vector, center), -1, 1)) if vector is not None else -1.
        result.append((row["expected"], label, native["class_score"], native["margin"],
                       native["assertion_score"], similarity, vector is not None))
    return result

def accepted(row, gate):
    return bool(gate is not None and row[6] and all(x>=y for x,y in zip(row[2:6],gate)))

def calibrate(rows):
    # Class-specific abstention unless enough positive and negative calibration
    # observations exist. Zero observed errors is not proof of a zero risk.
    gates={}
    for label in sorted({r[1] for r in rows if r[1]!=UNKNOWN}):
        positives=[r for r in rows if r[0]==label]
        negatives=[r for r in rows if r[0]!=label]
        if len(positives)<20 or len(negatives)<60:
            continue
        relevant=[r for r in rows if r[1]==label]
        # Require enough actually challenging negatives, not merely unrelated classes.
        if sum(r[0]!=label and r[6] for r in relevant)<10:
            continue
        best=None
        for score in (.60,.75,.90,.95,.99):
            for margin in (.15,.30,.50):
                for assertion in (.70,.85,.95):
                    for similarity in (.60,.75,.85,.90,.95,.98):
                        gate=(score,margin,assertion,similarity)
                        good=sum(r[0]==label and accepted(r,gate) for r in relevant)
                        bad=sum(r[0]!=label and accepted(r,gate) for r in relevant)
                        if good and not bad:
                            rank=(good,*gate)
                            if best is None or rank>best[0]: best=(rank,gate)
        if best: gates[label]=best[1]
    return gates

def measure(rows,gates):
    counts=Counter()
    per=defaultdict(Counter)
    for r in rows:
        expected,predicted=r[:2]
        candidate=predicted if accepted(r,gates.get(predicted)) else None
        for c in (counts,per[expected]):
            c["known" if expected!=UNKNOWN else "unknown"]+=1
            if expected==UNKNOWN: c["false_accept"]+=candidate is not None
            else:
                c["correct"]+=candidate==expected
                c["wrong"]+=candidate is not None and candidate!=expected
                c["abstain"]+=candidate is None
    return dict(counts=dict(counts),known_accuracy=counts["correct"]/counts["known"] if counts["known"] else None,
                unknown_false_acceptance=counts["false_accept"]/counts["unknown"] if counts["unknown"] else None,
                per_category={k:dict(v) for k,v in per.items()})

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--model-dir",type=Path,required=True)
    p.add_argument("--reviewed-split",type=Path,required=True)
    p.add_argument("--binary", type=Path, default=core.ROOT / "target/release/termsense")
    p.add_argument("--output",type=Path,required=True)
    a=p.parse_args()
    model,digest,params,_,scopes=load_model(a.model_dir)
    dataset_digest=sha256(a.reviewed_split)
    raw=load(a.reviewed_split)
    readiness=audit(raw)
    splits=reviewed(a.reviewed_split,[dict(id=k,programs=list(v)) for k,v in scopes.items()])
    if sha256(a.reviewed_split) != dataset_digest:
        raise ValueError("Reviewed split changed while loading")
    metadata=json.loads((a.model_dir/"report.json").read_text())
    # Require a training report bound to the exact reviewed split. The existing
    # synthetic model is intentionally not eligible for this evaluation.
    if metadata.get("reviewed_split_sha256")!=dataset_digest:
        raise ValueError("Retrain using this exact reviewed split before calibration")
    centers=centroids(params,splits["train"])
    calibration_rows = [row for row in raw if row["split"] == "calibration"]
    binary = a.binary.resolve(strict=True) if calibration_rows else None
    binary_digest = sha256(binary) if binary is not None else None
    cal = observations(params, centers, calibration_rows, binary, model, digest)
    if binary is not None and sha256(binary) != binary_digest:
        raise ValueError("Native binary changed during calibration")
    gates=calibrate(cal) if readiness["minimum_sample_gate_met"] else {}
    report=dict(schema_version=1,model_sha256=digest,dataset_sha256=dataset_digest,
                calibration_binary_sha256=binary_digest,
                readiness=readiness,centroid_count=len(centers),calibrated_classes=len(gates),
                gates={k:list(v) for k,v in gates.items()},
                centroids={k:v.tolist() for k,v in centers.items()},
                calibration=measure(cal,gates),validation=None,
                validation_deferred_to_native_runner=True,
                production_approved=False,independent_validation_claimed=False)
    write_new(a.output,report)
    print(json.dumps({k:v for k,v in report.items() if k not in ("centroids","gates")},indent=2))
if __name__=="__main__": main()
