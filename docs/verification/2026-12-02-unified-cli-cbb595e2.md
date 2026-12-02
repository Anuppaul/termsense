# Unified CLI dispatch at cbb595e2

The portable release A/B compares the 76d7187 reference to cbb595e2 after formatting. Both use the same pinned model and experimental pidfd setting with stderr redirected to `/dev/null`. Offline Debian 12 containers used one logical CPU and 128 MiB RAM. Each profile alternated reference, candidate, candidate, reference with 240 mixed cycles per run. Full-CPU stage timings are exploratory detailed measurements. Half-CPU inference timings use the original uninstrumented mixed workload.

| Wall-clock P95 | Reference (ms) | Candidate (ms) |
| --- | ---: | ---: |
| Full CPU, analyze | 1.300 / 1.264 | 1.278 / 1.311 |
| Full CPU, successful run capture | 1.843 / 1.701 | 1.684 / 1.751 |
| Full CPU, neural-expanded | 2.271 / 2.231 | 2.204 / 2.291 |
| Half CPU mixed, 100 ms period | 2.681 / 2.487 | 4.830 / 3.060 |
| Half CPU mixed, 2 ms period | 5.213 / 5.531 | 5.990 / 5.534 |

Stage timings overlap across repeats and show no repeatable speedup. The two 100 ms candidate repeats passed the 5 ms gate. Both 2 ms repeats failed, so the combined half-CPU gate remains open.

Release readiness, all 28 Python benchmark tests and all three Rust parser parity tests passed. The two binaries produced byte-identical stdout and stderr and matching exit status on 1,021 expanded-inference fixtures and eight CLI cases covering analyze, raw argument preservation, help and invalid arguments.

Reference SHA-256 `52147be5603ce6ec675fe1fc2942edc59d4779398d6c506ca5a4260766ab2f18`. Candidate SHA-256 `60866366f6d5ca71bc62764b5276bb97561590cfa49ce28a868a6293ec628519`. Model SHA-256 `975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1`.

[Raw samples and cgroup counters](2026-12-02-unified-cli-cbb595e2.jsonl)
