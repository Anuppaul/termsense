#!/usr/bin/env python3
"""Summarize exploratory detailed cold-profile TSV; never certify release gates."""
import argparse
import csv
import json
import math
from collections import defaultdict
from pathlib import Path

STAGES = ("deterministic", "inference", "launch_control", "successful_capture")
FIELDS = ("wall_us", "user_us", "system_us", "sched_cpu_ns", "runqueue_ns",
          "slices", "parent_user_us", "parent_system_us")

RESOURCE_FIELDS = ("minor_faults", "major_faults", "voluntary_switches",
                   "involuntary_switches", "max_rss_kib")

def p95(values):
    ordered = sorted(values)
    return ordered[math.ceil(.95 * len(ordered)) - 1]

def summarize(stream):
    reader = csv.DictReader(stream, delimiter="\t")
    resources = reader.fieldnames == ["stage", *FIELDS, *RESOURCE_FIELDS]
    if not resources and reader.fieldnames != ["stage", *FIELDS]:
        raise ValueError("Expected --detailed or --resources profile header")
    fields = FIELDS + RESOURCE_FIELDS if resources else FIELDS
    samples = defaultdict(list)
    sequence = []
    for row in reader:
        if len(sequence) >= 400000:
            raise ValueError("Oversized profile")
        if None in row or None in row.values() or row["stage"] not in STAGES:
            raise ValueError("Malformed profile record")
        values = {k: int(row[k]) for k in fields}
        if any(v < 0 for v in values.values()):
            raise ValueError("Negative timing or counter")
        samples[row["stage"]].append(values)
        sequence.append(row["stage"])
    if not sequence or len(sequence) > 400000:
        raise ValueError("Empty or oversized profile")
    count = len(samples["inference"])
    mixed = sequence[0] == STAGES[0]
    expected = list(STAGES if mixed else ("inference",)) * count
    if sequence != expected:
        raise ValueError("Incomplete or inconsistent workload cycles")
    stages = {}
    for name, rows in samples.items():
        child = [r["user_us"]+r["system_us"] for r in rows]
        parent = [r["parent_user_us"]+r["parent_system_us"] for r in rows]
        stages[name] = dict(samples=len(rows), wall_p95_ms=p95([r["wall_us"] for r in rows])/1000,
            child_cpu_p95_ms=p95(child)/1000, launcher_cpu_p95_ms=p95(parent)/1000,
            runqueue_p95_ms=p95([r["runqueue_ns"] for r in rows])/1e6,
            paired_wall_minus_child_cpu_p95_ms=p95([r["wall_us"]-c for r,c in zip(rows,child)])/1000,
            child_cpu_total_ms=sum(child)/1000, launcher_cpu_total_ms=sum(parent)/1000)
        if resources:
            stages[name]["resources"] = {
                field: {"p95": p95([r[field] for r in rows]),
                        "max": max(r[field] for r in rows)}
                for field in RESOURCE_FIELDS
            }
    total = sum(s["child_cpu_total_ms"]+s["launcher_cpu_total_ms"] for s in stages.values())
    return dict(workload="mixed" if mixed else "isolated", cycles=count,
                measured_cpu_per_cycle_ms=total/count, stages=stages,
                exploratory=True, release_gate_evaluated=False,
                limitation="Instrumentation changes workload; launcher CPU excludes inter-sample work. "
                           "Child CPU can include reaped descendants. Residual is not exclusively scheduler delay.")

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input",type=Path)
    args=parser.parse_args()
    if args.input.stat().st_size>64*1024*1024:
        raise ValueError("Profile exceeds size limit")
    with args.input.open() as stream:
        print(json.dumps(summarize(stream),indent=2))

if __name__=="__main__":
    main()
