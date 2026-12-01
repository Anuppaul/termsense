#!/usr/bin/env python3
"""Offline hybrid evidence candidates. Similarity is not entailment."""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import time

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

from audit_knowledge import ROOT, audit
from extract_evidence import load_source, extract, sha
from train_termsense_v3 import MODEL_SHA, TOKENIZER_SHA


class Encoder:
    def __init__(self, directory, threads):
        model = directory / "onnx/model_quint8_avx2.onnx"
        tokenizer = directory / "tokenizer.json"
        for path, expected in ((model, MODEL_SHA), (tokenizer, TOKENIZER_SHA)):
            if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
                raise ValueError("Unexpected encoder artifact: " + str(path))
        self.tokenizer = Tokenizer.from_file(str(tokenizer))
        self.tokenizer.enable_truncation(max_length=256)
        self.tokenizer.enable_padding()
        options = ort.SessionOptions()
        options.intra_op_num_threads = threads
        options.inter_op_num_threads = 1
        self.session = ort.InferenceSession(str(model), sess_options=options,
                                            providers=["CPUExecutionProvider"])
        self.names = {x.name for x in self.session.get_inputs()}
        if not {"input_ids","attention_mask"} <= self.names or self.names - {"input_ids","attention_mask","token_type_ids"}:
            raise ValueError("Unexpected model inputs")

    def encode(self, texts):
        result = []
        for offset in range(0,len(texts),16):
            batch = self.tokenizer.encode_batch(texts[offset:offset+16])
            mask = np.array([x.attention_mask for x in batch],dtype=np.int64)
            inputs = {"input_ids":np.array([x.ids for x in batch],dtype=np.int64),
                      "attention_mask":mask}
            if "token_type_ids" in self.names:
                inputs["token_type_ids"] = np.array([x.type_ids for x in batch],dtype=np.int64)
            output = self.session.run(["last_hidden_state"],inputs)[0]
            if output.ndim != 3 or output.shape[:2] != mask.shape:
                raise ValueError("Unexpected encoder output")
            pooled = (output*mask[...,None]).sum(axis=1)/np.maximum(mask.sum(axis=1,keepdims=True),1)
            norms = np.linalg.norm(pooled,axis=1,keepdims=True)
            if not np.isfinite(norms).all() or np.any(norms<=0):
                raise ValueError("Invalid embedding norm")
            result.append((pooled/norms).astype(np.float32))
        return np.concatenate(result,axis=0)


def hybrid(claim, index, similarities, threshold):
    lexical = { (p["start"],p["end"]):i+1 for i,p in enumerate(claim["candidates"]) }
    semantic_order = np.argsort(-similarities,kind="stable")
    semantic = {int(i):rank+1 for rank,i in enumerate(semantic_order[:12])
                if float(similarities[i]) >= threshold}
    ranked = []
    for i,(start,end,passage) in enumerate(index.parts):
        lr = lexical.get((start,end))
        sr = semantic.get(i)
        if lr is None and sr is None:
            continue
        # Reciprocal rank fusion, not a calibrated confidence probability.
        score = (1/(60+lr) if lr else 0)+(1/(60+sr) if sr else 0)
        ranked.append((score,start,end,i,lr,sr))
    chosen = []
    for score,start,end,i,lr,sr in sorted(ranked,key=lambda r:(-r[0],r[1])):
        if any(max(start,p["start"])<min(end,p["end"]) for p in chosen):
            continue
        chosen.append({"start":start,"end":end,"passage_sha256":sha(index.parts[i][2]),
                       "fusion_score":round(score,8),"cosine":float(similarities[i]),
                       "lexical_rank":lr,"semantic_rank":sr})
        if len(chosen)==3:
            break
    return chosen


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--cache",type=Path,required=True)
    p.add_argument("--model-dir",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--threads",type=int,default=2)
    p.add_argument("--threshold",type=float,default=.45)
    a=p.parse_args()
    if not 1<=a.threads<=16 or not 0<=a.threshold<=1:
        p.error("invalid threads or cosine threshold")
    if a.output.exists():
        raise FileExistsError(a.output)
    corpus_path=ROOT/"knowledge-draft-v2.json"
    corpus=json.loads(corpus_path.read_text())
    taxonomy=json.loads((ROOT/"taxonomy-v2.json").read_text())
    if audit(taxonomy,corpus)["missing_ids"]:
        raise ValueError("Incomplete corpus")
    start=time.perf_counter()
    encoder=Encoder(a.model_dir,a.threads)
    sources={u:load_source(a.cache,u) for u in sorted({e["source"] for e in corpus["entries"]})}
    groups={}
    for entry in corpus["entries"]:
        groups.setdefault(entry["source"],[]).append(entry)
    results=[]
    indexed=0
    for url,entries in groups.items():
        source=sources[url]
        rows=[extract(e,source) for e in entries]
        if source["status"]=="accessible":
            index=source["index"]
            vectors=encoder.encode([part[2] for part in index.parts])
            indexed+=len(vectors)
            claims=[c for row in rows for c in row["claims"]]
            queries=encoder.encode([c["claim"] for c in claims])
            for c,scores in zip(claims,queries@vectors.T):
                c["hybrid_candidates"]=hybrid(c,index,scores,a.threshold)
        else:
            for row in rows:
                for c in row["claims"]:
                    c["hybrid_candidates"]=[]
        results.extend(rows)
    claims=[c for row in results for c in row["claims"]]
    summary={
        "entries":len(results),"claims":len(claims),"indexed_passages":indexed,
        "lexical_candidates":sum(bool(c["candidates"]) for c in claims),
        "hybrid_candidates":sum(bool(c["hybrid_candidates"]) for c in claims),
        "semantic_only_claims":sum(not c["candidates"] and bool(c["hybrid_candidates"]) for c in claims),
        "unavailable_claims":sum(c["status"]=="source_unavailable" for c in claims),
        "hybrid_symptom_entries":sum(bool(r["claims"][0]["hybrid_candidates"]) for r in results),
        "hybrid_all_claim_entries":sum(all(c["hybrid_candidates"] for c in r["claims"]) for r in results),
        "source_status":dict(Counter(s["status"] for s in sources.values())),
        "verified_claims":0,"approved_training_entries":0,
        "elapsed_seconds":round(time.perf_counter()-start,3)}
    report={"schema_version":1,"method":"offline_bm25_minilm_rrf_candidates",
            "corpus_sha256":hashlib.sha256(corpus_path.read_bytes()).hexdigest(),
            "model_sha256":MODEL_SHA,"tokenizer_sha256":TOKENIZER_SHA,
            "cosine_threshold":a.threshold,"summary":summary,"entries":results}
    a.output.parent.mkdir(parents=True,exist_ok=True)
    with os.fdopen(os.open(a.output,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600),"w",encoding="utf-8") as out:
        json.dump(report,out,indent=2,ensure_ascii=True)
        out.write("\n")
    print(json.dumps(summary,indent=2))


if __name__=="__main__":
    main()
