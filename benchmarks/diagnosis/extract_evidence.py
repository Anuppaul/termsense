#!/usr/bin/env python3
"""Offline lexical evidence retrieval for draft knowledge, not entailment verification."""
import argparse
from collections import Counter
import hashlib
import json
import math
import os
from pathlib import Path
import re

from audit_knowledge import ROOT, audit, fingerprint
from check_sources import MAX_TEXT, validate_url

STOP = frozenset("a an the and or of to in on is are was were be by for with from as at it its this that can could may without inspect relevant exact requested affected".split())
ALIASES = {
    "filesystem.path_missing": ("ENOENT", "no such file or directory"),
    "filesystem.not_directory": ("ENOTDIR", "not a directory"),
    "filesystem.is_directory": ("EISDIR", "is a directory"),
    "filesystem.already_exists": ("EEXIST", "file exists"),
    "filesystem.read_only": ("EROFS", "read-only file system"),
    "filesystem.symlink_loop": ("ELOOP", "symbolic links"),
    "filesystem.name_too_long": ("ENAMETOOLONG",),
    "filesystem.cross_device_link": ("EXDEV",),
    "filesystem.file_busy": ("EBUSY",),
    "storage.allocation_failed": ("ENOSPC", "no space left on device"),
    "storage.quota_exceeded": ("EDQUOT",),
    "storage.io_error": ("EIO",),
    "system.permission_denied": ("EACCES", "EPERM"),
    "system.memory_allocation": ("ENOMEM",),
    "system.process_missing": ("ESRCH",),
    "network.connection_refused": ("ECONNREFUSED",),
    "network.connection_timeout": ("ETIMEDOUT",),
    "network.network_unreachable": ("ENETUNREACH",),
    "network.host_unreachable": ("EHOSTUNREACH",),
    "network.connection_reset": ("ECONNRESET",),
    "network.address_unavailable": ("EADDRNOTAVAIL",),
    "network.broken_pipe": ("EPIPE",),
    "node.port_in_use": ("EADDRINUSE",),
    "python.module_missing": ("ModuleNotFoundError",),
    "python.import_symbol_missing": ("ImportError",),
    "python.syntax_error": ("SyntaxError", "IndentationError"),
    "python.type_error": ("TypeError",),
    "python.value_error": ("ValueError",),
    "node.type_error": ("TypeError",),
}


def sha(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def tokens(text):
    return [w for w in re.findall(r"[a-z0-9]+", text.lower()) if w not in STOP and len(w)>1]


def windows(text, width=72, stride=36):
    words = list(re.finditer(r"\S+", text))
    result = []
    for i in range(0, len(words), stride):
        start = words[i].start()
        end = words[min(i+width, len(words))-1].end()
        result.append((start, end, text[start:end]))
        if i+width >= len(words):
            break
    return result


class Index:
    def __init__(self, text):
        self.parts = windows(text)
        self.counts = [Counter(tokens(p[2])) for p in self.parts]
        self.lengths = [sum(c.values()) for c in self.counts]
        self.avg = max(sum(self.lengths)/max(len(self.parts),1),1)
        self.df = Counter(w for c in self.counts for w in c)

    def retrieve(self, query, aliases=(), limit=3):
        terms = set(tokens(query))
        alias_terms = set(tokens(" ".join(aliases)))
        ranked = []
        for i, counts in enumerate(self.counts):
            common = terms & counts.keys()
            if not common:
                continue
            score = 0.0
            for term in common:
                tf = counts[term]
                idf = math.log(1+(len(self.parts)-self.df[term]+.5)/(self.df[term]+.5))
                score += idf*tf*2.2/(tf+1.2*(.25+.75*self.lengths[i]/self.avg))
            alias_hits = sorted(alias_terms & counts.keys())
            score += .5*len(alias_hits)
            start,end,passage = self.parts[i]
            ranked.append((score,start,end,passage,sorted(common),alias_hits))
        chosen = []
        for score,start,end,passage,matched,hits in sorted(ranked,key=lambda r:(-r[0],r[1])):
            if len(matched)<2 and not hits:
                continue
            if any(max(start,p["start"])<min(end,p["end"]) for p in chosen):
                continue
            chosen.append({"start":start,"end":end,"passage_sha256":sha(passage),
                           "score":round(score,6),"matched_terms":matched,"alias_hits":hits})
            if len(chosen)==limit:
                break
        return chosen


def load_source(cache, url):
    validate_url(url)
    path = cache / (sha(url)+".json")
    if not path.exists():
        return {"status":"missing_cache"}
    if path.stat().st_size > 2*1024*1024:
        raise ValueError("Oversized cache record")
    row = json.loads(path.read_text(encoding="utf-8"))
    if row.get("url") != url or row.get("source_verified") is not False:
        raise ValueError("Unexpected cache provenance")
    if row.get("status") != "accessible":
        return {k:row[k] for k in ("status","http_status","error_type","final_url") if k in row}
    validate_url(row["final_url"])
    text = row["text"]
    if not isinstance(text,str) or not text.strip() or len(text)>MAX_TEXT:
        raise ValueError("Invalid cached text")
    if not re.fullmatch(r"[a-f0-9]{64}",row["body_sha256"]):
        raise ValueError("Invalid recorded response digest")
    return {"status":"accessible","body_sha256":row["body_sha256"],
            "text_sha256":sha(text),"final_url":row["final_url"],
            "text_truncated":row["text_truncated"],"index":Index(text)}


def extract(entry, source):
    aliases = ALIASES.get(entry["id"],())
    claims = [("symptom",entry["symptom"])]
    claims += [("hypothesis:"+str(i),v) for i,v in enumerate(entry["hypotheses"])]
    claims += [("verification",entry["verification"])]
    output = []
    for kind, claim in claims:
        # Alias expansion only for symptom; avoid transferring symptom matches
        # into apparent support for hypotheses or verification instructions.
        extra = aliases if kind=="symptom" else ()
        hits = source["index"].retrieve(claim+" "+" ".join(extra),extra) if source["status"]=="accessible" else []
        output.append({"field":kind,"claim":claim,"candidates":hits,
                       "status":"candidate_passages" if hits else
                       ("no_lexical_match" if source["status"]=="accessible" else "source_unavailable"),
                       "decision":"pending"})
    return {"id":entry["id"],"entry_fingerprint":fingerprint(entry),"source":entry["source"],
            "source_metadata":{k:v for k,v in source.items() if k!="index"},
            "claims":output,"review_state":"pending","approved":False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    args = parser.parse_args()
    taxonomy=json.loads((ROOT/"taxonomy-v2.json").read_text())
    corpus_path=ROOT/"knowledge-draft-v2.json"
    corpus=json.loads(corpus_path.read_text())
    if audit(taxonomy,corpus)["missing_ids"]:
        raise ValueError("Incomplete corpus")
    sources={url:load_source(args.cache,url) for url in sorted({e["source"] for e in corpus["entries"]})}
    entries=[extract(e,sources[e["source"]]) for e in corpus["entries"]]
    counts=Counter(c["status"] for e in entries for c in e["claims"])
    summary={"entries":len(entries),"sources":len(sources),
             "source_status":dict(Counter(s["status"] for s in sources.values())),
             "claims":sum(counts.values()),"claim_status":dict(counts),
             "entries_with_symptom_candidates":sum(bool(e["claims"][0]["candidates"]) for e in entries),
             "entries_with_candidates_for_every_claim":sum(all(c["candidates"] for c in e["claims"]) for e in entries),
             "verified_claims":0,"approved_training_entries":0,
             "unavailable_sources":[{"url":u,**s} for u,s in sources.items() if s["status"]!="accessible"]}
    report={"schema_version":1,"corpus_sha256":hashlib.sha256(corpus_path.read_bytes()).hexdigest(),
            "method":"offline_bm25_lexical_candidates","summary":summary,"entries":entries}
    args.output.parent.mkdir(parents=True,exist_ok=True)
    with os.fdopen(os.open(args.output,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600),"w",encoding="utf-8") as out:
        json.dump(report,out,indent=2,ensure_ascii=True)
        out.write("\n")
    print(json.dumps(summary,indent=2))


if __name__=="__main__":
    main()
