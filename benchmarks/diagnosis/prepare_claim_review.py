#!/usr/bin/env python3
"""Prepare a content-bound claim review queue; never approve or modify runtime knowledge."""
import argparse
import hashlib
import json
import os
from pathlib import Path
from audit_knowledge import ROOT, audit, fingerprint
from extract_evidence import sha

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--evidence", type=Path, required=True)
    p.add_argument("--cache", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    args = p.parse_args()
    path = ROOT / "knowledge-draft-v2.json"
    corpus = json.loads(path.read_text(encoding="utf-8"))
    audit(json.loads((ROOT / "taxonomy-v2.json").read_text()), corpus)
    report = json.loads(args.evidence.read_text(encoding="utf-8"))
    if report["corpus_sha256"] != hashlib.sha256(path.read_bytes()).hexdigest():
        raise ValueError("Evidence belongs to a different corpus revision")
    by_id = {e["id"]: e for e in corpus["entries"]}
    seen = set()
    queue = []
    for item in report["entries"]:
        id_ = item["id"]
        entry = by_id[id_]
        if id_ in seen or item["entry_fingerprint"] != fingerprint(entry) or item["source"] != entry["source"]:
            raise ValueError("Duplicate or stale evidence entry")
        seen.add(id_)
        expected = {"symptom": entry["symptom"], "verification": entry["verification"]}
        expected.update({f"hypothesis:{i}": h for i, h in enumerate(entry["hypotheses"])})
        fields = set()
        meta = item["source_metadata"]
        text = None
        if meta["status"] == "accessible":
            cache_path = args.cache / (sha(entry["source"]) + ".json")
            if cache_path.stat().st_size > 2 * 1024 * 1024:
                raise ValueError("Oversized cache record")
            cache = json.loads(cache_path.read_text(encoding="utf-8"))
            if (cache["url"] != entry["source"] or cache["status"] != "accessible"
                    or cache["body_sha256"] != meta["body_sha256"]
                    or cache["final_url"] != meta["final_url"]
                    or sha(cache["text"]) != meta["text_sha256"]):
                raise ValueError("Cached source changed since extraction")
            text = cache["text"]
        for claim in item["claims"]:
            field = claim["field"]
            if field in fields or expected.get(field) != claim["claim"]:
                raise ValueError("Duplicate or modified claim")
            fields.add(field)
            passages = []
            for candidate in claim["candidates"]:
                a, b = candidate["start"], candidate["end"]
                if text is None or type(a) is not int or type(b) is not int or not 0 <= a < b <= len(text):
                    raise ValueError("Invalid passage span")
                passage = text[a:b]
                if sha(passage) != candidate["passage_sha256"]:
                    raise ValueError("Passage content mismatch")
                passages.append({"start": a, "end": b, "sha256": sha(passage), "text": passage})
            queue.append({"id": id_, "entry_fingerprint": fingerprint(entry),
                          "field": field, "claim": claim["claim"], "source": entry["source"],
                          "source_status": meta["status"], "passages": passages,
                          "decision": "pending", "review_note": ""})
        if fields != expected.keys():
            raise ValueError("Missing claim")
    if seen != by_id.keys():
        raise ValueError("Missing entry")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with os.fdopen(os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf-8") as stream:
        json.dump({"schema_version": 1, "corpus_sha256": report["corpus_sha256"],
                   "claims": queue, "production_eligible": False}, stream, indent=2)
        stream.write("\n")
    print(json.dumps({"entries": len(seen), "claims": len(queue),
                      "claims_with_passages": sum(bool(q["passages"]) for q in queue),
                      "verified": 0, "approved": 0, "output": str(args.output)}, indent=2))

if __name__ == "__main__":
    main()
