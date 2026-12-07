# Embedded model verification at b191e09a

Release-readiness passed for the standard build after replacing the build-script weight iteration with fixed-size chunks required by Clippy. All 35 Python tests passed. The embedded build passed Clippy and a locked release build. The build rejected an incorrect digest and a model with a matching digest but a non-finite weight. The standard executable rejected the embedded selector. The feature build rejected the wrong runtime digest and conflicting selectors. Embedded inference also ran in an offline container with only the executable mounted.

The same feature-enabled executable returned byte-identical stdout and stderr with matching successful exit status across 1,021 embedded/external synthetic comparisons. An OOD fixture exercised both calibration admission and abstention with identical outputs. Production approval stayed disabled.

## Paired cold inference

The same embedded-feature executable ran both modes, with identical model weights. Each scenario alternated external, embedded, embedded, external. Each repeat used 240 cycles of the existing uninstrumented mixed workload in offline Debian 12 containers pinned to one logical CPU with 128 MiB RAM and the same pidfd setting.

| Inference wall-clock P95 | External | Embedded |
| --- | ---: | ---: |
| Full CPU, 100 ms period | 3.295 / 3.379 ms | 2.022 / 1.865 ms |
| Half CPU, 100 ms period | 51.921 / 3.572 ms | 1.912 / 2.252 ms |
| Half CPU, 2 ms period | 7.699 / 6.422 ms | 4.403 / 3.997 ms |

The 5% development comparator accepted all scenarios. Every embedded half-CPU repeat met the strict 5 ms target on this host and workload. The external path still missed the target. The standard release build keeps the embedded feature disabled and independent field validation remains blocked.

Executable SHA-256 `1601af98522b973b7dd480534f6d16a4bf44089a79572e7f80ab94fad2a4b911`. Model SHA-256 `975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1`.

[Raw samples and cgroup counters](2026-12-03-embedded-model-b191e09a.jsonl) · [Performance comparator output](2026-12-03-embedded-model-b191e09a-comparison.json)
