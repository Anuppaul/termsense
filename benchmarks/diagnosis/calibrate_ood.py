#!/usr/bin/env python3
"""Experimental centroid OOD rejection and per-class calibration.
Centroids use training observations only; thresholds use calibration only.
Validation is evaluation-only. No production approval or runtime changes.
"""
import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path
import numpy as np
import train_termsense as core
from train_expanded import reviewed, UNKNOWN
from independent_dataset import audit, load
from evaluate_expanded import load_model
from review_dataset import write_new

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

def observations(params, labels, scopes, centers, rows):
    result=[]
    for p,t,expected,_ in rows:
        ids=core.features(p,t)
        h,probs,assertion=core.forward(params,ids)
        order=np.argsort(-probs,kind="stable")
        a,b=order[:2]
        label=labels[a]
        v=unit(h)
        center=centers.get(label)
        similarity=float(np.clip(np.dot(v,center),-1,1)) if v is not None and center is not None else -1.
        eligible=bool(ids.size and label!=UNKNOWN and p in scopes.get(label,set()) and center is not None)
        result.append((expected,label,float(probs[a]),float(probs[a]-probs[b]),assertion,similarity,eligible))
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
    p.add_argument("--output",type=Path,required=True)
    a=p.parse_args()
    _,digest,params,labels,scopes=load_model(a.model_dir)
    raw=load(a.reviewed_split)
    readiness=audit(raw)
    splits=reviewed(a.reviewed_split,[dict(id=k,programs=list(v)) for k,v in scopes.items()])
    dataset_digest=hashlib.sha256(a.reviewed_split.read_bytes()).hexdigest()
    metadata=json.loads((a.model_dir/"report.json").read_text())
    # Require a training report bound to the exact reviewed split. The existing
    # synthetic model is intentionally not eligible for this evaluation.
    if metadata.get("reviewed_split_sha256")!=dataset_digest:
        raise ValueError("Retrain using this exact reviewed split before calibration")
    centers=centroids(params,splits["train"])
    cal=observations(params,labels,scopes,centers,splits["calibration"])
    gates=calibrate(cal) if readiness["minimum_sample_gate_met"] else {}
    val=observations(params,labels,scopes,centers,splits["validation"])
    report=dict(schema_version=1,model_sha256=digest,dataset_sha256=dataset_digest,
                readiness=readiness,centroid_count=len(centers),calibrated_classes=len(gates),
                gates={k:list(v) for k,v in gates.items()},
                centroids={k:v.tolist() for k,v in centers.items()},
                calibration=measure(cal,gates),validation=measure(val,gates),
                production_approved=False,independent_validation_claimed=False)
    write_new(a.output,report)
    print(json.dumps({k:v for k,v in report.items() if k not in ("centroids","gates")},indent=2))
if __name__=="__main__": main()
