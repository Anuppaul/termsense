#!/usr/bin/env python3
"""Prepare review manifests and split explicitly approved local observations.

No automatic approval. Review decisions are bound to the exact record content.
Groups stay together, including variants collected in separate runs.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def fingerprint(record):
    return hashlib.sha256(json.dumps(record, sort_keys=True, separators=(",", ":"),
                                     ensure_ascii=True).encode()).hexdigest()


def read_records(paths):
    taxonomy = json.loads((ROOT / "data/taxonomy-v2.json").read_text())
    classes = {c for d in taxonomy["domains"] for c in d["classes"]}
    records = {}
    for path in paths:
        with path.open(encoding="utf-8") as stream:
            for line in stream:
                if not line.strip():
                    continue
                r = json.loads(line)
                if (r["schema_version"] != 1 or (r["proposed_label"] is not None and r["proposed_label"] not in classes)
                        or r["review_state"] != "unreviewed" or r["split"] != "unassigned"
                        or r["provenance"] != "controlled_local_execution"
                        or r["assertion"] != "observed_failure" or r["confirmed_cause"] is not False
                        or type(r["exit_status"]) is not int or not 1 <= r["exit_status"] <= 255
                        or not r["text"].strip() or len(r["text"].encode()) > 65536):
                    raise ValueError("Invalid observation")
                records[fingerprint(r)] = r
    if not records:
        raise ValueError("No observations")
    return records, classes


def write_new(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600),
                   "w", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2, ensure_ascii=True)
        stream.write("\n")


def prepare(records, output):
    items = [{"fingerprint": key, "program": r["program"], "text": r["text"],
              "proposed_label": r["proposed_label"], "decision": "pending",
              "reviewed_label": None} for key, r in sorted(records.items())]
    write_new(output, items)
    return {"review_items": len(items), "approved": 0}


def split(records, classes, review, output):
    decisions = json.loads(review.read_text(encoding="utf-8"))
    seen = set()
    approved = {}
    for d in decisions:
        key = d["fingerprint"]
        if key in seen or key not in records:
            raise ValueError("Duplicate or unknown review fingerprint")
        seen.add(key)
        r = records[key]
        if any(d[k] != r[k] for k in ("program", "text", "proposed_label")):
            raise ValueError("Review text does not match original observation")
        if d["decision"] not in ("pending", "reject", "approve"):
            raise ValueError("Invalid review decision")
        if d["decision"] != "approve":
            continue
        label = d["reviewed_label"]
        if label != "__unknown__" and label not in classes:
            raise ValueError("Approved observation requires a taxonomy label or explicit __unknown__")
        text_key = (r["program"], " ".join(r["text"].lower().split()))
        if text_key in approved and approved[text_key]["expected"] != label:
            raise ValueError("Conflicting labels for duplicate text")
        # Conservative grouping by reviewed category + program, not fixture ID.
        group = label + ":" + r["program"]
        bucket = int(hashlib.sha256(group.encode()).hexdigest()[:8], 16) % 100
        partition = "train" if bucket < 70 else "calibration" if bucket < 85 else "validation"
        approved[text_key] = {"id": key, "program": r["program"], "text": r["text"],
                              "expected": label, "group": group, "split": partition,
                              "provenance": r["provenance"], "review_state": "reviewed",
                              "confirmed_cause": False, "exit_status": r["exit_status"]}
    if not approved:
        raise ValueError("No explicitly approved records; review first")
    rows = list(approved.values())
    counts = {p: {"known": sum(r["split"] == p and r["expected"] != "__unknown__" for r in rows),
                  "unknown": sum(r["split"] == p and r["expected"] == "__unknown__" for r in rows)}
              for p in ("train", "calibration", "validation")}
    write_new(output, rows)
    return {"reviewed_unique_rows": len(rows), "splits": counts,
            "training_ready": False,
            "reason": "Manual coverage and independent-source review still required"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("prepare", "split"))
    parser.add_argument("--inputs", type=Path, nargs="+", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--review", type=Path)
    args = parser.parse_args()
    records, classes = read_records(args.inputs)
    if args.mode == "prepare":
        result = prepare(records, args.output)
    else:
        if args.review is None:
            parser.error("split requires --review")
        result = split(records, classes, args.review, args.output)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
