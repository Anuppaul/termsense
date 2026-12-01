# Diagnostic retrieval benchmark

## Current smoke baseline

From repository root, build with cargo build --release --locked, then run:

```sh
python3 benchmarks/diagnosis/evaluate.py
```

The evaluator invokes the actual Rust retrieve CLI for each case, checks that no root cause is confirmed, measures top-1/top-3 retrieval, unknown false acceptance, coverage, cold CLI wall-clock latency and binary bytes. It exits nonzero on a mismatched case. Python is only a development dependency.

The 23 cases in cases.jsonl are hand-authored synthetic smoke fixtures, including 5 unsupported or wrong-context examples. They deliberately overlap known corpus signatures. They are not an independently held-out dataset and cannot establish model quality or production accuracy.

## Next model evaluation gate

Collect independently labeled real-world cases, retain source and license metadata, group by issue/source to avoid duplicate leakage, and reserve a held-out test set. Tune abstention on validation data only. Compare lexical, fastText, MiniLM INT8 and BGE-small with the same frozen corpus and test inputs. Record model revision, artifact hashes, tokenizer and runtime versions, CPU architecture, warm p50/p95, peak RSS and total installed bytes. No AI model is selected or integrated in this batch.

The lexical score counts tokens in the longest matching pattern; it is not a probability or verified confidence. The retrieve command is separate from diagnose, and returns hypotheses rather than confirmed causes.
