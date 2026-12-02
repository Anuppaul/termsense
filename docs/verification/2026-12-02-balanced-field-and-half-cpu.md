# Balanced field review and half-CPU retest

Date 2026-12-02 (Asia/Kolkata). Performance baseline `77718bd3e28a725a69eecd5aa187750380fb1ee4`.

## Field review proposal

The [public seed](../../benchmarks/diagnosis/data/public-field-seed.json) contains 240 proposed observations, including 206 newly collected excerpts. The [proposed partition map](../../benchmarks/diagnosis/data/public-field-split-proposal.json) assigns each incident to one partition. Screening checked the public report for a terminal diagnostic and Linux context, preserved the issue link, and sanitized hosts and paths. Curl diagnostic numbers are based on the [curl exit-code reference](https://everything.curl.dev/cmdline/exitcode.html). Existing rows with reported process statuses retain their original evidence.

| Proposed partition | Known candidates | Unknown candidates | Curl | Other tools |
| --- | ---: | ---: | ---: | ---: |
| Calibration | 60 | 60 | 113 | 7 |
| Validation | 60 | 60 | 111 | 9 |

The prepared rows contain 240 distinct source URLs, normalized diagnostics and model feature vectors. Reports and diagnostics that differ only in numeric fields stay in one partition. This collection is heavily concentrated in curl. Human review determines whether each excerpt is authentic, on the reported platform, correctly labeled, and independent of related incidents. Per-class calibration coverage and training coverage require separate evidence.

Prepare an editable queue from a fresh checkout as follows. The partition values are proposals. Each decision remains pending and every reviewed label is unset.

```sh
review=$(mktemp -d)
python3 benchmarks/diagnosis/independent_dataset.py prepare \
  --input benchmarks/diagnosis/data/public-field-seed.json \
  --output "$review/review-queue.json"
python3 - "$review/review-queue.json" <<'PY'
import json, sys
from pathlib import Path
queue = Path(sys.argv[1])
plan = json.loads(Path('benchmarks/diagnosis/data/public-field-split-proposal.json').read_text())
partition = {group: split for split, groups in plan.items() for group in groups}
rows = json.loads(queue.read_text())
for item in rows:
    item['partition'] = partition[item['record']['source_group']]
queue.write_text(json.dumps(rows, indent=2) + '\n')
PY
```

Splitting the pending queue exported zero reviewed rows. Native validation returned status 2 with null metrics and all four minimum-sample blockers. Independent accuracy and false acceptance are still unmeasured.

## Low-end retest

The candidate hashes character n-grams from reusable stack buffers and scans the scores once for the top two classes. It preserves the tokenizer limits and uses the lower class index when scores tie. The 1,021-case Rust/Python parity run reproduced the baseline results and the same maximum score delta of `5.350530680736654e-07`. New Rust tests cover tie order and exact Python feature IDs at the tokenizer limits.

Portable amd64 binaries ran in offline Debian 12 containers with 128 MiB memory and affinity to one logical CPU, using the same model digest and input. The comparative runs alternated baseline/candidate/candidate/baseline to reduce run-order effects. Each cell shows two P95 observations from 240 new processes per workload and run.

| Profile | Baseline expanded P95 | Candidate expanded P95 |
| --- | ---: | ---: |
| One CPU, short diagnostic | 3.562 and 3.637 ms | 3.512 and 3.953 ms |
| Half CPU, continuous mixed workload, 100 ms period | 4.333 and 52.968 ms | 53.356 and 53.195 ms |
| Half CPU, same workload, 2 ms period | 7.948 and 8.319 ms | 7.921 and 7.935 ms |
| One CPU, dense diagnostic with 4,090 active features | 16.102 and 16.643 ms | 14.817 and 15.418 ms |

The dense input showed a repeatable reduction and produced identical JSON results. The short diagnostic showed no consistent latency improvement. Under the continuous half-CPU profile, the 100 ms scheduler period throttled 39–41 periods out of 40–41 in every run. Cutting the period to 2 ms reduced the tail but the P95 still exceeded 5 ms. The sustained latency gate remains open. These are constrained-host tests. Physical low-end hardware timing is still unmeasured.

```text
Local release readiness PASS
Python field and calibration tests 18 passed
Field proposal count and partition-isolation checks PASS
Native independent validation BLOCKED (zero approved cases)
```
