# Independent field collection and low-end latency retest

Date 2026-12-02 (Asia/Kolkata). Baseline `a41b5af98346a67855da4f802410ca1c6d442221`.

## Independent field review

Added 14 reports to the [public field seed](../../benchmarks/diagnosis/data/public-field-seed.json), bringing it to 34 candidates from 34 distinct reports. The queue covers `apt-get`, `cargo`, `curl`, `dd`, `docker`, `git`, `npm`, `podman`, and `python3`. There are 22 proposed taxonomy labels and 12 candidates that require a decision on taxonomy coverage. All 34 decisions are pending. The source record includes the original issue, Linux context, exit-status basis, and reuse basis. Hosts and private paths in selected excerpts were replaced with placeholders. Curl codes were checked against the [curl exit-code reference](https://everything.curl.dev/cmdline/exitcode.html).

```sh
review=$(mktemp -d)
python3 benchmarks/diagnosis/independent_dataset.py prepare \
  --input benchmarks/diagnosis/data/public-field-seed.json --output "$review/review-queue.json"
```

Check the source, program, diagnostic wording, platform, status and reuse basis. Edit `decision`, and for approvals set `reviewed_label` and `partition`. Use `__unknown__` when human review confirms that the case falls outside the taxonomy. Keep the observation and fingerprint intact, and assign all observations from one incident to one partition. Then export the reviewed split with `independent_dataset.py split`.

The queue prepared successfully. The empty approved split made the native validator return status 2 with `metrics: null`. Calibration and validation each need at least 60 known and 60 unknown reviewed observations. Training evidence is additional. Accuracy and false acceptance remain unmeasured.

## Low-end P95

The expanded model loader and the consensus gate each parsed the embedded draft catalog in the baseline. The loader now takes class IDs and program scopes from the consensus gate's validated, cached catalog in lexical class order. Model pins, score computation and experimental approval rules still apply.

Both portable Debian 12 binaries ran offline on the same host core with a 128 MiB limit and the same model digest. Each profile exercised 240 fresh CLI processes per workload. The paced profile used a 75 ms interval between iterations. Timings include process launch and inference with normal filesystem caching.

| CPU profile | Baseline P50 / P95 | Candidate P50 / P95 | Throttled periods, baseline / candidate |
| --- | ---: | ---: | ---: |
| One CPU, continuous | 3.501 / 3.830 ms | 3.354 / 3.579 ms | 0/21 / 5/21 |
| Half CPU, paced | 3.612 / 3.914 ms | 3.500 / 3.732 ms | 1/205 / 0/204 |
| Half CPU, continuous | 3.492 / 53.376 ms | 3.347 / 52.943 ms | 40/41 / 40/41 |

The continuous half-CPU profile still exceeds the 5 ms target. Cgroup statistics recorded about 1.99 seconds of throttling on each binary. Paced requests met the latency target under the same quota. Shortening the CFS period kept the same half-CPU allowance and lowered candidate P95 to 8.508 ms at a 10 ms period and 7.951 ms at a 4 ms period. Neither period met the target. The candidate also passed deterministic and expanded inference under QEMU Nehalem. These are constrained-host results. Physical low-end hardware timing remains unmeasured.

```text
Baseline binary SHA-256  d66d2f892c02bdd5da1604bfe5ffda89ec18228cfb26410b55755b1635987b33
Candidate binary SHA-256 ef4e522d2d989985987b4ab3f1472ce6099c94f0ad03f47b2056164099932029
Model SHA-256            975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1
Matched synthetic cases  1021
Native/Python parity failures 0
Maximum score difference 5.350530680736654e-07, equal for baseline and candidate
Release readiness PASS
Python field and calibration tests 18 passed
```

Stable publication remains gated on reviewed independent accuracy and false acceptance, and on the required latency target.
