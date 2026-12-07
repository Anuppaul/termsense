#!/usr/bin/env python3
"""Validate collected diagnostic records without treating proposed labels as truth."""
import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    args = parser.parse_args()
    taxonomy = json.loads((ROOT / "data/taxonomy-v2.json").read_text(encoding="utf-8"))
    classes = [c for domain in taxonomy["domains"] for c in domain["classes"]]
    if len(set(classes)) != len(classes):
        raise ValueError("Duplicate taxonomy class")
    seen_ids, seen_text = set(), set()
    labels = {}
    rows = 0
    for line in args.dataset.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if (r["schema_version"] != 1 or r["proposed_label"] not in classes
                or type(r["exit_status"]) is not int or not 1 <= r["exit_status"] <= 255
                or r["confirmed_cause"] is not False or r["review_state"] != "unreviewed"
                or r["split"] != "unassigned" or r["assertion"] != "observed_failure"
                or r["provenance"] != "controlled_local_execution"
                or not r["text"].strip() or len(r["text"].encode("utf-8")) > 65536):
            raise ValueError("Invalid or unsupported observation")
        key = (r["program"], " ".join(r["text"].lower().split()))
        if r["id"] in seen_ids or key in seen_text:
            raise ValueError("Duplicate observation")
        seen_ids.add(r["id"])
        seen_text.add(key)
        labels[r["proposed_label"]] = labels.get(r["proposed_label"], 0) + 1
        rows += 1
    if not rows:
        raise ValueError("Empty dataset")
    print(json.dumps({"observations": rows, "proposed_classes": len(classes),
                      "observed_classes": len(labels), "class_counts": labels,
                      "reviewed_training_rows": 0, "root_causes_verified": 0,
                      "sha256": hashlib.sha256(args.dataset.read_bytes()).hexdigest()}, indent=2))


if __name__ == "__main__":
    main()
