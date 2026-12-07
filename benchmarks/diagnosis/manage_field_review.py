#!/usr/bin/env python3
"""Rebuild a pending review queue without losing explicit human decisions.

Reports candidate coverage separately from approved coverage. Does not invent
domain labels for unknown observations, fetch sources, or approve any record.
"""
import argparse
import json
from collections import Counter
from pathlib import Path

import independent_dataset as dataset
from review_dataset import fingerprint, write_new

DECISIONS = ("pending", "approve", "reject")
DECISION_FIELDS = ("decision", "reviewed_label", "reviewed_domain", "partition")

def merge(observations, existing=(), proposals=None):
    proposals = proposals or {}
    fresh = dataset.prepare(observations)
    index = {}
    for item in existing:
        key = item["fingerprint"]
        if key in index or fingerprint(item["record"]) != key:
            raise ValueError("Duplicate or modified prior review")
        if item["decision"] not in DECISIONS:
            raise ValueError("Invalid prior review decision")
        index[key] = item
    for item in fresh:
        key = item["fingerprint"]
        old = index.pop(key, None)
        if old is not None:
            if old["record"] != item["record"]:
                raise ValueError("Prior record mismatch")
            for field in DECISION_FIELDS:
                if field in old:
                    item[field] = old[field]
        else:
            item["partition"] = proposals.get(item["record"]["source_group"])
        if item["partition"] not in (*dataset.SPLITS, None):
            raise ValueError("Invalid partition")
    if index:
        raise ValueError("Prior observations missing from inputs; refusing to discard reviews")
    # Validate approved entries and partitions before producing the new queue.
    dataset.audit(dataset.split(fresh))
    return fresh

def summarize(items):
    domains = {d: Counter() for d in (*dataset.REVIEW_DOMAINS, "unassigned")}
    programs = Counter()
    decisions = Counter()
    incidents = {d: set() for d in domains}
    for item in items:
        r = item["record"]
        decision = item["decision"]
        decisions[decision] += 1
        programs[r["program"]] += 1
        # Unreviewed unknown candidates are deliberately not assigned a domain.
        label = item["reviewed_label"] if decision == "approve" else r["proposed_label"]
        domain = (dataset.review_domain(label, item.get("reviewed_domain") if decision == "approve" else None)
                  if label is not None else None) or "unassigned"
        counter = domains[domain]
        counter[decision] += 1
        counter["known_candidate" if label not in (None, dataset.UNKNOWN) else "unknown_candidate"] += 1
        url = r.get("source_evidence", {}).get("url")
        incidents[domain].add((r["source_group"], url.lower() if url else None))
    per_domain = {}
    for domain, c in domains.items():
        per_domain[domain] = dict(pending=c["pending"], approved=c["approve"], rejected=c["reject"],
            known_candidate=c["known_candidate"], unknown_candidate=c["unknown_candidate"],
            source_incidents=dataset.incident_count(incidents[domain]),
            approved_shortfall=max(0, dataset.DOMAIN_TARGET-c["approve"]) if domain!="unassigned" else None,
            candidate_shortfall=max(0, dataset.DOMAIN_TARGET-c["approve"]-c["pending"]) if domain!="unassigned" else None)
    return dict(candidates=len(items), decisions={d:decisions[d] for d in DECISIONS},
                programs=dict(programs.most_common()), per_domain=per_domain,
                approved_coverage=dataset.audit(dataset.split(items))["coverage"],
                production_approved=False)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", type=Path, nargs="+", required=True)
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--proposal", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    observations = [r for path in args.inputs for r in dataset.load(path)]
    if len(observations)>dataset.MAX_ROWS:
        raise ValueError("Combined input exceeds row limit")
    proposals={}
    if args.proposal:
        raw=json.loads(args.proposal.read_text())
        for part,groups in raw.items():
            if part not in dataset.SPLITS:
                raise ValueError("Unknown proposed partition")
            for group in groups:
                if group in proposals:
                    raise ValueError("Duplicate proposed source group")
                proposals[group]=part
    items=merge(observations, dataset.load(args.previous) if args.previous else [], proposals)
    report=summarize(items)
    write_new(args.output,items)
    write_new(args.report,report)
    print(json.dumps(report,indent=2))

if __name__=="__main__":
    main()
