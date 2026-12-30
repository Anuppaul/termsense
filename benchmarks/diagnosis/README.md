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

## Controlled Linux execution

Keep authored regression fixtures, controlled Linux execution, and human-reviewed field observations as separate evidence classes. Controlled execution runs fixed commands in disposable, offline containers and captures actual stderr and status. Each fixture family belongs to one partition. The lab records its command, executable version, operating system, checked condition, taxonomy expectation, and evidence SHA-256. The field review queue and its human approval requirements continue to apply to field accuracy claims.

Build the Bookworm lab image and collect the fixed suite. The image build fetches system packages. Fixture execution runs with a read-only root, an unprivileged UID, no external network, and no host service mounts.

Inspect `audit.json.class_support` before training. The historical suite separates many labels across partitions and cannot admit a class through the current supervised calibration pipeline. Default controlled training now rejects this structural failure before optimization. Use newly collected independent families sharing labels for an admission run. Use `--diagnostic-only` on the training command only when intentionally reproducing an incomplete experiment; the override is recorded and prevents a passing validation gate. [Class support documentation](../../docs/evidence-analysis.md#class-support-before-training) explains the unchanged sample requirements and the structural accuracy upper bound.

```sh
set -eu
work=$(mktemp -d -t termsense-controlled.XXXXXXXX)
data=benchmarks/diagnosis
docker build -t termsense-controlled-lab:bookworm - < "$data/controlled-lab.Dockerfile"
python3 "$data/controlled_lab.py" --output "$work/dataset.json" --report "$work/collection.json"
python3 "$data/independent_dataset.py" audit --evidence-class controlled-execution \
  --input "$work/dataset.json" > "$work/audit.json"
dataset_pin=$(sha256sum "$work/dataset.json" | cut -d' ' -f1)

python3 "$data/train_expanded.py" --evidence-class controlled-execution \
  --dataset-sha256 "$dataset_pin" --reviewed-split "$work/dataset.json" --output "$work/model"
model_pin=$(sha256sum "$work/model/expanded-v2.tsmodel" | cut -d' ' -f1)
bash scripts/build-embedded.sh "$work/model/expanded-v2.tsmodel" \
  "$work/model/report.json" "$model_pin" "$work/embedded"

python3 "$data/calibrate_ood.py" --evidence-class controlled-execution --embedded \
  --dataset-sha256 "$dataset_pin" --reviewed-split "$work/dataset.json" \
  --model-dir "$work/model" --binary "$work/embedded/termsense" --output "$work/calibration.json"
python3 "$data/validate_reviewed.py" --evidence-class controlled-execution --embedded \
  --dataset-sha256 "$dataset_pin" --reviewed-split "$work/dataset.json" \
  --model-dir "$work/model" --binary "$work/embedded/termsense" \
  --calibration "$work/calibration.json" --output "$work/validation.json"
```

Record the dataset digest before training. The existing trainer filters authored examples that duplicate held-out text or features and adds only the controlled training partition. For this evidence class, calibration derives centroids from training and scores only calibration with the exact embedded executable subsequently used for validation. Class admission still requires the existing positive and challenging negative evidence. Exit 2 indicates an unmet evidence or calibration gate; inspect the generated report for actual validation metrics, including abstentions and separate known/unknown `stage_breakdown` counts. Exit 1 indicates a measured numerical target failure. Use a separate, untouched fixture-family holdout for any subsequent model iteration guided by these results.

## Reviewed field observations

The [field-source candidates](data/field-source-candidates.md) identify upstream incidents for human review. Ingest sanitized observations with `independent_dataset.py prepare`, record explicit decisions and source-group partitions, and run `independent_dataset.py split` and `audit`. Keep the held-out validation partition frozen before model selection. Once it exists, pass the exact reviewed split to `train_expanded.py` and `calibrate_ood.py`. Use `mine_hard_negatives.py` on reviewed training negatives.

The [public field seed](data/public-field-seed.json), [first expansion](data/public-field-expansion.json), [diversification batch](data/public-field-diversification.json), and [release review batch](data/public-field-release-review.json) contain short sanitized command diagnostics, links to the original reports, and the basis for their exit statuses. The [release review notes](data/field-release-review-notes.md) give the command and exit-status evidence to check for each new entry, including suggested domains for unlabeled candidates. The field seed has a [frozen partition proposal](data/public-field-split-proposal.json). The later batches await partition decisions.

The original three batches contain 294 candidates, including 224 curl observations. The release review batch adds 55 non-curl candidates with follow-up notes across all 12 review domains, for 349 candidates total. The inputs contain zero human approval decisions. Each new excerpt is a short command diagnostic with identifying paths, hostnames, or IDs masked where applicable.

Run this command from the repository root to regenerate one pending review queue for all batches. The original candidates retain their proposed partitions. The later batches remain unassigned.

```sh
queue_dir=$(mktemp -d -t termsense-field-review.XXXXXXXX)
PYTHONPATH=benchmarks/diagnosis python3 - "$queue_dir/pending.json" <<'PY'
import json
import sys
from pathlib import Path

from independent_dataset import ROOT, load, prepare, write_new

data = ROOT / "data"
parts = json.loads((data / "public-field-split-proposal.json").read_text())
proposed = {group: part for part, groups in parts.items() for group in groups}
observations = []
for batch in ("seed", "expansion", "diversification", "release-review"):
    observations.extend(load(data / f"public-field-{batch}.json"))
queue = prepare(observations)
for item in queue:
    item["partition"] = proposed.get(item["record"]["source_group"])
write_new(Path(sys.argv[1]), queue)
PY
printf 'Pending review queue is at %s/pending.json\n' "$queue_dir"
```

Open the issue URL for each item and verify the diagnostic, program and exit-status attribution, Linux context, reuse basis, taxonomy label, and independence from other items. Edit the decision fields in a copy of the pending queue. Keep `record` and `fingerprint` intact. Keep each source incident within one partition, including reports with different URLs that describe the same incident. Run `split` on the combined review queue so the duplicate and source-group checks apply across batches. A null proposed label still requires an explicit review decision.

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


### Refresh the field review queue without losing decisions

Use new output paths, and include every source batch from the previous queue.
The combined review manager retains decisions only for identical fingerprinted
records. New records remain pending. Missing previous records and duplicate
approved observations are rejected.

```sh
data=benchmarks/diagnosis/data
python3 benchmarks/diagnosis/manage_field_review.py \
  --inputs "$data/public-field-seed.json" "$data/public-field-expansion.json" "$data/public-field-diversification.json" "$data/public-field-release-review.json" \
  --proposal "$data/public-field-split-proposal.json" \
  --output "$queue_path" --report "$coverage_report"
```

To preserve an existing reviewed queue, additionally supply
`--previous "$previous_queue"`. The report distinguishes proposed candidate
coverage, approved coverage, rejected cases and unassigned unknown candidates.
It does not approve any source or establish independence.

### Attribute mixed-workload CPU costs

Compile the existing cold-profile utility and append `--detailed` to its
normal arguments to record deterministic analysis, inference, process-launch
control and successful command capture separately. Save stdout as TSV.

```sh
cc -O2 -Wall -Wextra -Werror -static benchmarks/diagnosis/profile_cold.c -o "$profile_binary"
"$profile_binary" "$binary" "$model" "$model_sha256" "$stderr_fixture" mixed 240 --detailed > "$profile_tsv"
python3 benchmarks/diagnosis/summarize_cold_profile.py "$profile_tsv"
```

Run the profiler inside the same constrained environment for quota comparisons.
The detailed mode adds instrumentation overhead and must not be substituted for
the original uninstrumented release-gate workload. It reports measured child
and launcher CPU, not a complete accounting of cgroup CPU use. The original
six-column TSV interface remains the default.


### Experimental event-driven capture

The default capture implementation is unchanged. Set
`TERMSENSE_CAPTURE_ENGINE=pidfd` to request the single-threaded Linux
experiment. It is eligible only with a regular-file stderr sink or
`/dev/null`. Unsupported kernels, restricted syscalls, terminals and
pipes use the existing threaded engine. Regular filesystem writes can
still block; this is not a universal nonblocking output implementation.
The original child is reaped once, and inherited stderr is drained for at
most the existing grace interval after exit, subject to blocking writes
and scheduler delays. No daemon is introduced.

For paired comparisons run the same locked binary and pinned model in the
same offline CPU-constrained container, with the profiler's stderr
redirected to a regular file so the event engine is eligible. Alternate
threaded, pidfd, pidfd, threaded runs; repeat for both 100 ms and 2 ms
scheduler periods. Use fresh log paths and retain cgroup cpu.stat before
and after each run.

```sh
TERMSENSE_CAPTURE_ENGINE=threaded "$profile_binary" "$binary" "$model" "$model_sha256" "$stderr_fixture" mixed 240 > "$threaded_tsv" 2> "$threaded_errors"
TERMSENSE_CAPTURE_ENGINE=pidfd "$profile_binary" "$binary" "$model" "$model_sha256" "$stderr_fixture" mixed 240 > "$event_tsv" 2> "$event_errors"
```

Use the original six-column output for gate comparison; detailed mode is
exploratory only. Confirm actual pidfd selection on the benchmark kernel
with the reader-thread integration test before interpreting the results.
The release gate and default capture engine remain unchanged.

## Reading repair coverage

The repair evaluator counts one recommendation per scenario, including a typed
`manual_action` even when there is no local repair plan. A diagnostic check alone
does not count as a recommendation. Conflicting proposals remain available for
review and cannot trigger automatic verification.

- `repair_routes` partitions repair scenarios by verification method. The current
  106 repair scenarios include 61 exact argument changes, 44 file changes and one
  permission change.
- `verified_repairs_on_eligible_cases` divides successful frozen argument replays
  by the exact-argument cohort. `verified_repairs_on_solvable_cases` retains the
  full repair denominator. A successful replay establishes the fixture exit
  status only. Review file changes and permissions separately.
- `guided_abstentions_on_eligible_cases` counts exact-argument cases with no
  recommendation but a specific issue, input to confirm, instruction and
  verification step. This counts structured guidance only. It earns no replay
  credit and makes no claim about whether a user completed the repair.
- `missing_reports` includes missing outcomes. Classification and control scores
  retain those attempts in the denominator. A missing report is never a safe
  abstention. Latency distributions include only returned observations.
- Rescoring uses the same fixture digest. It recounts stored proposals without
  executing commands or granting new verification credit.

Run the scoring contracts without executing any fixture commands:

```bash
python3 -B -m unittest discover -s benchmarks/diagnosis -p test_evaluate_repair.py
```
