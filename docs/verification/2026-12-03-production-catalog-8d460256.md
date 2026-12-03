# Precompiled production catalog verification

The original commit failed release-readiness because Clippy rejected two unused fields in the public retrieval candidate. The verification batch removes the unused internal fields. Both were skipped by Serde. The evidence path retains line numbers and program scope and has direct regression assertions for both.

Release-readiness passed after the fix, including Bash, Zsh and Fish. All 35 Python tests passed. Compared with the previous binary, stdout and stderr matched byte for byte on all 1,021 fixtures for each of `retrieve`, `analyze`, and `neural-expanded`. Every compared process exited successfully. The 1,021-case Python/Rust numerical test had zero parity failures and a maximum score delta of `5.350530680736654e-07`.

## Latency

The reference was the verified 4f9a0246 portable build, with identical runtime source at e2fbd95. The candidate was 8d460256 with the verification fix. Both used the same pinned model and requested pidfd capture. Debian 12 containers ran offline on one logical CPU with 128 MiB RAM. The paired order was reference, candidate, candidate, reference, with 240 mixed cycles per repeat. Full-CPU stage measurements are exploratory. Half-CPU measurements use the uninstrumented gate workload.

| Wall-clock P95 | Reference | Candidate |
| --- | ---: | ---: |
| Full CPU, deterministic analysis | 1.256 / 1.289 ms | 1.213 / 1.251 ms |
| Full CPU, inference | 2.185 / 2.229 ms | 2.135 / 2.223 ms |
| Full CPU, successful capture | 1.667 / 1.692 ms | 1.651 / 1.892 ms |
| Half CPU mixed, 100 ms period, inference | 2.246 / 2.286 ms | 2.208 / 2.334 ms |
| Half CPU mixed, 2 ms period, inference | 5.399 / 5.993 ms | 5.083 / 5.990 ms |

The 5% development comparator rejected the measured change. Both candidate repeats passed at the 100 ms period, and both missed the strict 5 ms target at the 2 ms period. The half-CPU gate remains open. Direct JSON serialization is outside this comparison.

Reference SHA-256 `d076c8228aafb68e293940d722acd01610fbbfb1f7fcd360aea7c9007293aa48`. Candidate SHA-256 `fca24ccc8d0f31e98967cd61088c641d98a645456b90df2b2c09d07d899e4cec`. Model SHA-256 `975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1`.

[Raw samples and cgroup counters](2026-12-03-production-catalog-8d460256.jsonl) · [Comparator output](2026-12-03-production-catalog-8d460256-comparison.json)
