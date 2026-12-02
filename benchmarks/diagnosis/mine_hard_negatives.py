#!/usr/bin/env python3
"""Mine hard negatives from reviewed TRAIN observations only.
Calibration and validation are never used for training selection.
"""
import argparse
import hashlib
import json
from pathlib import Path
from collections import Counter
from evaluate_expanded import load_model
from train_expanded import scores, reviewed
from independent_dataset import audit, load
from review_dataset import write_new

def mine(rows, predictions, limit):
    if len(rows)!=len(predictions):
        raise ValueError("Prediction count mismatch")
    ranked=[]
    for row,result in zip(rows,predictions):
        if row["split"]!="train" or row["expected"]!="__unknown__":
            raise ValueError("Only reviewed training negatives may be mined")
        label,predicted,score,margin,assertion,eligible=result
        if label!="__unknown__":
            raise ValueError("Prediction label mismatch")
        if eligible and predicted!="__unknown__":
            ranked.append((score,margin,assertion,row["id"],predicted))
    ranked.sort(key=lambda r:(-r[0],-r[1],-r[2],r[3]))
    return [dict(id=i,predicted=p,score=s,margin=m,assertion=a)
            for s,m,a,i,p in ranked[:limit]]

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--model-dir",type=Path,required=True)
    p.add_argument("--reviewed-split",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--limit",type=int,default=200)
    a=p.parse_args()
    if not 1<=a.limit<=10000: p.error("limit must be 1..10000")
    _,digest,params,labels,scopes=load_model(a.model_dir)
    rows=load(a.reviewed_split)
    audit(rows)
    reviewed(a.reviewed_split,[dict(id=k,programs=list(v)) for k,v in scopes.items()])
    negatives=[r for r in rows if r["split"]=="train" and r["expected"]=="__unknown__"]
    predictions=scores(params,labels,scopes,[(r["program"],r["text"],r["expected"],None) for r in negatives])
    selected=mine(negatives,predictions,a.limit)
    report=dict(model_sha256=digest,dataset_sha256=hashlib.sha256(a.reviewed_split.read_bytes()).hexdigest(),
                eligible_training_negatives=len(negatives),selected=selected,
                predicted_categories=dict(Counter(r["predicted"] for r in selected)),
                calibration_used=False,validation_used=False,production_approved=False)
    write_new(a.output,report)
    print(json.dumps({k:v for k,v in report.items() if k!="selected"}|{"selected_count":len(selected)},indent=2))
if __name__=="__main__": main()
