#!/usr/bin/env python3
"""Audit draft knowledge and prepare a content-bound source review manifest.

A schema pass or a documentation URL is not evidence of factual correctness.
No network access, model training, or automatic approvals are performed.
"""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parent / "data"
FIELDS = {"id", "programs", "symptom", "hypotheses", "verification", "confusable",
          "source", "source_status", "review_state", "license"}


def fingerprint(record):
    return hashlib.sha256(json.dumps(record, sort_keys=True, separators=(",", ":"),
                                     ensure_ascii=True).encode()).hexdigest()


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def strings(value):
    return isinstance(value, list) and bool(value) and all(nonempty(x) for x in value)


def audit(taxonomy, corpus):
    if taxonomy["schema_version"] != 1 or corpus["schema_version"] != 1:
        raise ValueError("Unsupported schema version")
    domains = {}
    for domain in taxonomy["domains"]:
        name = domain["domain"]
        if name in domains or not strings(domain["classes"]):
            raise ValueError("Invalid domain")
        if any(not c.startswith(name + ".") for c in domain["classes"]):
            raise ValueError("Class/domain mismatch")
        domains[name] = domain["classes"]
    classes = [c for group in domains.values() for c in group]
    if len(set(classes)) != len(classes):
        raise ValueError("Duplicate taxonomy IDs")
    ids = set()
    for entry in corpus["entries"]:
        if set(entry) != FIELDS:
            raise ValueError("Unexpected knowledge fields")
        name = entry["id"]
        if name not in classes or name in ids:
            raise ValueError("Invalid or duplicate entry: " + name)
        ids.add(name)
        if not all(strings(entry[k]) for k in ("programs", "hypotheses", "confusable")):
            raise ValueError("Invalid list field: " + name)
        if any(len(set(entry[k])) != len(entry[k]) for k in ("programs", "hypotheses", "confusable")):
            raise ValueError("Repeated list value: " + name)
        if not all(nonempty(entry[k]) for k in ("symptom", "verification", "license")):
            raise ValueError("Empty text field: " + name)
        if name in entry["confusable"] or not set(entry["confusable"]) <= set(classes):
            raise ValueError("Invalid confusable mapping: " + name)
        url = urlsplit(entry["source"])
        if url.scheme != "https" or not url.hostname or url.username or url.password:
            raise ValueError("Invalid reference URL: " + name)
        if entry["review_state"] != "draft" or entry["source_status"] != "reference_pending_review":
            raise ValueError("Unexpected review status: " + name)
    return {"taxonomy_classes": len(classes), "domains": len(domains),
            "knowledge_drafts": len(ids), "missing_ids": sorted(set(classes)-ids),
            "domain_coverage": dict(Counter(x.split(".")[0] for x in sorted(ids))),
            "unique_reference_urls": len({e["source"] for e in corpus["entries"]}),
            "verified_sources": 0, "approved_training_entries": 0}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--review-output", type=Path)
    args = parser.parse_args()
    taxonomy_file = ROOT / "taxonomy-v2.json"
    corpus_file = ROOT / "knowledge-draft-v2.json"
    taxonomy = json.loads(taxonomy_file.read_text(encoding="utf-8"))
    corpus = json.loads(corpus_file.read_text(encoding="utf-8"))
    result = audit(taxonomy, corpus)
    if result["missing_ids"]:
        raise ValueError("Incomplete corpus")
    result["corpus_sha256"] = hashlib.sha256(corpus_file.read_bytes()).hexdigest()
    if args.review_output:
        manifest = [{"fingerprint": fingerprint(e), "entry": e, "decision": "pending",
                     "source_checked": False, "review_note": ""}
                    for e in corpus["entries"]]
        args.review_output.parent.mkdir(parents=True, exist_ok=True)
        with os.fdopen(os.open(args.review_output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600),
                       "w", encoding="utf-8") as stream:
            json.dump(manifest, stream, indent=2, ensure_ascii=True)
            stream.write("\n")
        result["review_items"] = len(manifest)
    result["schema_pass"] = True
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
