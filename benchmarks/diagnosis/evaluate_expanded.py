#!/usr/bin/env python3
"""Measure expanded native inference, numerical parity and synthetic rejection.
These fixtures are not independent field validation and never approve a model.
"""
import argparse
import hashlib
import json
import math
import os
import statistics
import subprocess
import time
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np
import train_termsense as core
import train_expanded as expanded
import evaluate_draft as draft


def load_model(directory):
    path = directory / "expanded-v2.tsmodel"
    raw = path.read_bytes()
    report = json.loads((directory / "report.json").read_text())
    catalog = core.ROOT / "benchmarks/diagnosis/data/knowledge-draft-v2.json"
    entries = json.loads(catalog.read_text())["entries"]
    labels = [expanded.UNKNOWN] + sorted(e["id"] for e in entries)
    shapes = [(4096,32),(32,123),(123,),(32,),(1,)]
    digest = hashlib.sha256(raw).hexdigest()
    if (len(raw) != 540664 or raw[:8] != b"TSNV2F32"
            or report["sha256"] != digest or report["labels"] != labels
            or report["catalog_sha256"] != hashlib.sha256(catalog.read_bytes()).hexdigest()):
        raise ValueError("Expanded artifact provenance mismatch")
    flat = np.frombuffer(raw, dtype="<f4", offset=8)
    if not np.isfinite(flat).all() or np.max(np.abs(flat)) > 100:
        raise ValueError("Invalid model weights")
    params, offset = [], 0
    for shape in shapes:
        size = math.prod(shape)
        params.append(flat[offset:offset+size].reshape(shape))
        offset += size
    return path, digest, params, labels, {e["id"]: set(e["programs"]) for e in entries}


def cases():
    entries, signatures = draft.load_catalog()
    rows = draft.synthetic_cases(entries, signatures)
    # Additional authored hard negatives: same program, related vocabulary,
    # but no assertion of a specific supported failure.
    for i, (p,t) in enumerate([
        ("python3","Import completed; no missing module was reported."),
        ("python3","The module exists but the application returned a custom error."),
        ("apt","Package index inspection finished; no package error was observed."),
        ("git","The documentation discusses repository authentication and merge conflicts."),
        ("cargo","Compiler diagnostic category was not determined."),
        ("node","The server reports an application-specific failure."),
        ("docker","Container inspection returned an unfamiliar diagnostic."),
        ("systemctl","The unit name is valid; the application reported a custom failure."),
        ("cat","Permission denied was not observed."),
        ("curl","The network connection was not refused; a custom error occurred."),
        ("gcc","error: fatal error: no such file or directory"),
        ("gcc","fatal error: main.c: No such file or directory"),
    ]):
        rows.append(dict(id=f"hard-negative:{i}",program=p,text=t,expected=None,
                         family="authored_hard_negative",status=1,incomplete=False))
    return rows


def reference(params, labels, case):
    if case["incomplete"] or not 1 <= case["status"] <= 128:
        return None, 0, (0.,0.,0.)
    ids = core.features(case["program"],case["text"])
    if not ids.size:
        return None,0,(0.,0.,0.)
    _, probs, asserted = core.forward(params,ids)
    order = np.argsort(-probs,kind="stable")
    a,b = order[:2]
    return labels[a],int(ids.size),(float(probs[a]),float(probs[a]-probs[b]),asserted)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--model-dir",type=Path,required=True)
    p.add_argument("--binary",type=Path,default=core.ROOT/"target/release/termsense")
    p.add_argument("--output",type=Path,required=True)
    args = p.parse_args()
    model,digest,params,labels,scopes = load_model(args.model_dir)
    binary = args.binary.resolve(strict=True)
    rows = cases()
    counts, families, categories = Counter(),defaultdict(Counter),defaultdict(Counter)
    failures, parity, times = [],[],[]
    max_delta = 0.
    for case in rows:
        expected = case["expected"]
        label,n,ref = reference(params,labels,case)
        argv = [str(binary),"neural-expanded",case["program"],"--status",str(case["status"]),
                "--model",str(model),"--sha256",digest]
        if case["incomplete"]:
            argv.append("--incomplete")
        start = time.perf_counter_ns()
        result = subprocess.run(argv,input=case["text"],text=True,capture_output=True,check=True,timeout=10)
        times.append((time.perf_counter_ns()-start)/1e6)
        native = json.loads(result.stdout)
        actual = (native["class_score"],native["margin"],native["assertion_score"])
        delta = max(abs(a-b) for a,b in zip(ref,actual))
        max_delta = max(max_delta,delta)
        if (native["top_label"] != label or native["feature_count"] != n or delta > 1e-5
                or native["candidate"] is not None or native["experimental"] is not True):
            parity.append(dict(id=case["id"],delta=delta,reference=label,native=native["top_label"]))
        # Counterfactual fixed V1 threshold, for measurement ONLY. Does not
        # alter the native scores-only runtime or approve any class.
        candidate = label if (label in scopes and case["program"] in scopes[label]
                              and all(x>=y for x,y in zip(actual,(.60,.15,.70)))) else None
        consensus = native["consensus"]
        accepted = consensus["experimental_candidate"]
        if consensus["production_approved"] is not False or (accepted is not None and accepted != candidate):
            raise ValueError("Consensus isolation invariant violated")
        counts["cases"] += 1
        for counter in (counts,families[case["family"]]):
            counter["known" if expected else "unknown"] += 1
            if expected:
                counter["raw_top1_correct"] += label == expected
                counter["gated_correct"] += candidate == expected
                counter["wrong_known"] += candidate is not None and candidate != expected
                counter["known_abstain"] += candidate is None
                counter["consensus_correct"] += accepted == expected
                counter["consensus_wrong"] += accepted is not None and accepted != expected
                counter["consensus_abstain"] += accepted is None
            else:
                counter["false_accept"] += candidate is not None
                counter["consensus_false_accept"] += accepted is not None
        if expected:
            categories[expected]["known"] += 1
            categories[expected]["raw_top1_correct"] += label == expected
            categories[expected]["gated_correct"] += candidate == expected
            categories[expected]["consensus_correct"] += accepted == expected
        if candidate != expected or accepted != expected:
            failures.append(dict(id=case["id"],expected=expected,returned=candidate,consensus=accepted,consensus_reason=consensus["reason"],top_label=label))
    times.sort()
    report = dict(schema_version=1,dataset="signature_derived_and_authored_not_independent",
                  model_sha256=digest,model_bytes=model.stat().st_size,
                  binary_bytes=binary.stat().st_size,counts=dict(counts),
                  raw_known_accuracy=counts["raw_top1_correct"]/counts["known"],
                  simulated_known_accuracy=counts["gated_correct"]/counts["known"],
                  simulated_unknown_false_acceptance=counts["false_accept"]/counts["unknown"],
                  consensus_known_accuracy=counts["consensus_correct"]/counts["known"],
                  consensus_unknown_false_acceptance=counts["consensus_false_accept"]/counts["unknown"],
                  max_score_delta=max_delta,parity_failures=parity,
                  cold_cli_p50_ms=statistics.median(times),cold_cli_p95_ms=times[math.ceil(.95*len(times))-1],
                  per_family={k:dict(v) for k,v in families.items()},
                  per_category={k:dict(v) for k,v in categories.items()},failures=failures,
                  production_approved=False,independent_validation=False)
    with os.fdopen(os.open(args.output,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600),"w") as f:
        json.dump(report,f,indent=2)
    print(json.dumps({k:v for k,v in report.items() if k not in ("per_family","per_category","failures","parity_failures")},indent=2))
    print("Parity failures:",len(parity),"Simulated gate errors:",len(failures))
    return int(bool(parity))


if __name__ == "__main__":
    raise SystemExit(main())
