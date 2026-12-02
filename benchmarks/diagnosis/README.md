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

## Expanded experimental candidate

From the repository root, build the CLI and use a development Python environment with NumPy. Choose an unused model directory and unused report paths.

```sh
cargo build --release --locked
python3 benchmarks/diagnosis/train_expanded.py --epochs 30 --output "$model_dir"
python3 benchmarks/diagnosis/evaluate_expanded.py --model-dir "$model_dir" --output "$evaluation_report"
python3 benchmarks/diagnosis/compare_models.py --v1 "$native_v1" --v2-dir "$model_dir" \
  --v3 "$distilled_v3_npz" --output "$comparison_report"
```

The 30-epoch run was chosen after inspecting synthetic misses. The synthetic gate measures repeatable behavior on those fixtures. The distilled V3 comparison uses its recorded thresholds and measures warm Python inference. V1 and expanded V2 timings include cold Rust CLI startup.

## Reviewed field observations

The [field-source candidates](data/field-source-candidates.md) identify upstream incidents for human review. Ingest sanitized observations with `independent_dataset.py prepare`, record explicit decisions and source-group partitions, and run `independent_dataset.py split` and `audit`. Keep the held-out validation partition frozen before model selection. Once it exists, pass the exact reviewed split to `train_expanded.py` and `calibrate_ood.py`. Use `mine_hard_negatives.py` on reviewed training negatives.

The [public field seed](data/public-field-seed.json) and [multi-tool expansion seed](data/public-field-expansion.json) contain short sanitized command diagnostics, links to their reports, and the basis for their exit statuses. Prepare the expansion as a separate pending queue until a reviewer assigns incidents to partitions. `prepare` preserves and fingerprints provenance. The source report must stay within one partition even if multiple source-group identifiers refer to it. Review the proposed label, Linux context, reuse basis and exit status before approving each row. Keep the candidate records and their fingerprints intact when entering review decisions.

Known observations inherit the domain of their reviewed taxonomy label. For an approved unknown observation, set `reviewed_domain` on the review queue item to one of the domains reported under `coverage.per_domain`, excluding `unassigned`. Use the command and observed failure context for this decision. Legacy unknown rows without a domain remain visible under `unassigned`.

Training checks the held-out partition for duplicate features. `calibrate_ood.py` uses the release binary to score the calibration partition. It fits thresholds only for cases that can reach the native consensus gate and records the binary digest in the calibration report. Use `--binary` to select a different build. Training and calibration defer held-out metrics to the native validator. Once the reviewed splits and calibration report are frozen, measure the exact Rust runtime on the `validation` partition.

```sh
python3 benchmarks/diagnosis/validate_reviewed.py --reviewed-split "$reviewed_split" \
  --model-dir "$model_dir" --calibration "$calibration_report" --output "$held_out_report"
```

The native report includes per-domain known accuracy and unknown false acceptance. Rates with no observations are null. Validation coverage requires known and unknown observations in each of the 12 domains, at least two declared source incidents per domain, and zero unassigned validation rows. Group identifiers and shared report URLs are resolved together when counting incidents. The report also tracks progress toward 100 reviewed observations per domain across all partitions.

Exit status 2 signals an unmet sample, calibration or coverage requirement. If a calibration and sufficient samples are available, the report can still contain measured results for an incomplete domain mix. Status 1 means the dataset meets the coverage requirements and misses a numerical target. Status 0 means the supplied split meets the coverage and numerical targets. Human review of source independence and release approval is required.

An explicit calibration report can further restrict the experimental Rust consensus. Supply both independently recorded SHA-256 digests.

```sh
target/release/termsense neural-expanded git --status 128 \
  --model "$model_dir/expanded-v2.tsmodel" --sha256 "$model_sha256" \
  --calibration "$calibration_report" --calibration-sha256 "$calibration_sha256" < sanitized-stderr
```

An absent class gate or a score below its calibrated floor withholds the experimental candidate. The output reports the OOD assessment and preserves the scores for inspection.

For terminal capture, set `TERMSENSE_EXPERIMENTAL=1` and supply absolute paths in `TERMSENSE_EXPANDED_MODEL` and `TERMSENSE_EXPANDED_CALIBRATION`. Set the matching digests in `TERMSENSE_EXPANDED_MODEL_SHA256` and `TERMSENSE_EXPANDED_CALIBRATION_SHA256`. An admitted candidate appears as supplemental experimental evidence after a failed command.
