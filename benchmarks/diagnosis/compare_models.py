#!/usr/bin/env python3
"""Compare existing V1 and V2 on the same fixtures. No promotion.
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
from evaluate_expanded import cases, load_model
from train_termsense import ROOT
from review_dataset import write_new

def evaluate(binary, argv, rows, expanded):
    count=Counter()
    times=[]
    failures=[]
    for row in rows:
        args=[str(binary),argv[0],row["program"],"--status",str(row["status"]),*argv[1:]]
        if row["incomplete"]: args.append("--incomplete")
        start=time.perf_counter_ns()
        data=json.loads(subprocess.run(args,input=row["text"],text=True,capture_output=True,
                                      check=True,timeout=10).stdout)
        times.append((time.perf_counter_ns()-start)/1e6)
        if data["experimental"] is not True: raise ValueError("Isolation invariant")
        if expanded:
            if data["candidate"] is not None or data["consensus"]["production_approved"] is not False:
                raise ValueError("Expanded model isolation invariant")
            candidate=data["consensus"]["experimental_candidate"]
        else: candidate=data["candidate"]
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

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--v1",type=Path,required=True)
    p.add_argument("--v2-dir",type=Path,required=True)
    p.add_argument("--binary",type=Path,default=ROOT/"target/release/termsense")
    p.add_argument("--output",type=Path,required=True)
    a=p.parse_args()
    v2,digest,*_=load_model(a.v2_dir)
    labels={e["id"] for e in json.loads((ROOT/"knowledge/linux-errors-v1.json").read_text())["entries"]}
    all_rows=cases()
    shared=[r for r in all_rows if r["expected"] is None or r["expected"] in labels]
    result=dict(dataset="previously_inspected_synthetic_not_independent",production_approved=False,
                v1_sha256=hashlib.sha256(a.v1.read_bytes()).hexdigest(),v2_sha256=digest,
                shared_cases=len(shared),expanded_cases=len(all_rows),
                v1_shared=evaluate(a.binary,["neural-predict","--model",str(a.v1)],shared,False),
                v2_shared=evaluate(a.binary,["neural-expanded","--model",str(v2),"--sha256",digest],shared,True),
                v2_expanded=evaluate(a.binary,["neural-expanded","--model",str(v2),"--sha256",digest],all_rows,True))
    write_new(a.output,result)
    print(json.dumps(result,indent=2))
if __name__=="__main__": main()
