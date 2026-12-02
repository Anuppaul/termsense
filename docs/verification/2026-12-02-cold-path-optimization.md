# Cold inference optimization and CPU quota retest

Date 2026-12-02 (Asia/Kolkata). Source baseline `d492b23`. The model, experimental decision thresholds, artifact checks and strict half-CPU wall-clock P95 gate remain the same.

## Cold inference stages

Measurements use 120 new CLI processes per binary with temporary stage timers, pinned to one logical CPU in offline Debian 12 containers. Values are P95 microseconds. Catalog JSON parsing is part of the baseline catalog initialization time. Feature hashing is part of prediction. Stage percentiles should be read individually.

| Stage | Baseline P95 | Optimized P95 |
| --- | ---: | ---: |
| CLI argument parsing | 321.062 µs | 107.731 µs |
| Model open, size check and read | 714.966 µs | 688.195 µs |
| SHA-256 verification | 378.973 µs | 383.123 µs |
| Model weights decode and validation | 580.215 µs | 27.440 µs |
| Catalog JSON parsing | 421.973 µs | Moved to build |
| Catalog initialization and validation | 654.795 µs | Moved to build |
| Catalog access for model loading | 26.080 µs | 0.050 µs |
| Feature hashing | 50.440 µs | 55.220 µs |
| Prediction including feature hashing | 90.691 µs | 86.941 µs |
| Diagnostic consensus | 127.291 µs | 128.781 µs |

The build validates the existing draft, taxonomy and signatures using the same rules before generating immutable lookup tables. The model reads a bounded regular file, checks size, magic, the pinned digest and every weight, then uses the verified bytes for numerical inference. The CLI uses the same Clap argument definitions for both parsing paths. Help and malformed arguments go through the complete CLI. Feature hashing uses fixed buffers and a bucket bitset. The score loop walks contiguous class weights while retaining the arithmetic order within each class.

With auto-vectorization enabled, the full-CPU isolated process CPU P95 values were 2.839 and 2.677 ms. Disabling loop and SLP vectorization for the application crate yielded 2.910 and 2.721 ms. This whole-CLI comparison does not isolate the benefit to a single loop. No ISA-specific build is required. Thin LTO with one codegen unit gave smaller binaries, but the comparison did not show a repeatable half-CPU wall-clock improvement. The release compiler profile stays at its previous settings.

## Half-CPU gate

The paired confirmation used the fresh release build without stage timers. Offline Debian 12 amd64 containers ran with 128 MiB of memory and affinity to one logical CPU on a Ryzen 7 5700X. Each run started 240 inference processes. The order was baseline, optimized, optimized, baseline. Mixed runs alternate deterministic analysis, inference, a direct process launch and explicit successful command capture. Isolated runs launch inference continuously with no extra workload or pacing.

| CPU quota and workload | Baseline wall P95 (ms) | Optimized wall P95 (ms) | Optimized process CPU P95 (ms) |
| --- | ---: | ---: | ---: |
| 1 CPU, mixed | 3.296 / 3.587 | 2.300 / 2.255 | 2.212 / 2.184 |
| 1 CPU, isolated | 3.492 / 3.176 | 2.404 / 2.331 | 2.331 / 2.268 |
| 0.5 CPU, 100 ms period, mixed | 4.704 / 53.052 | 2.618 / 51.602 | 2.310 / 2.380 |
| 0.5 CPU, 100 ms period, isolated | 52.758 / 52.162 | 7.671 / 2.351 | 3.487 / 2.223 |
| 0.5 CPU, 2 ms period, mixed | 7.989 / 7.989 | 6.237 / 6.404 | 2.588 / 2.896 |
| 0.5 CPU, 2 ms period, isolated | 7.939 / 7.949 | 5.958 / 5.653 | 2.357 / 2.218 |

The full-CPU mixed baseline improved by about 30–37% in these two paired runs. At half CPU the strict wall-clock gate still fails. In the 100 ms mixed repeats the cgroup was throttled for 29/29 and 30/30 measured periods, with 231 and 226 of 240 samples below 5 ms. Both 2 ms mixed repeats also failed. The independent validation gate remains blocked because the 288 candidates carry zero human approvals.

The [retest log](2026-12-02-cold-path-retest.jsonl) preserves both confirmation and exploratory runs. It includes the stage timings, `wait4` child CPU measurements, child run-queue stats, and cgroup throttle counter deltas. Parent and child wall-clock overhead is included from launch through observed exit.

## Reproduction and regression

Compile the [cold-process benchmark](../../benchmarks/diagnosis/profile_cold.c) with `cc -O2 -Wall -Wextra -Werror -static`. Copy the benchmark, release executable, pinned model and an input file containing `fatal: not a git repository` plus a newline into the same fixture directory. The example uses the original half-CPU quota.

```sh
docker run --rm --network none --memory 128m --cpuset-cpus 0 \
  --cpu-quota 50000 --cpu-period 100000 -v "$fixture_dir:/fixture:ro" \
  debian:12 /bin/bash -ec '
    cat /sys/fs/cgroup/cpu.max /sys/fs/cgroup/cpu.stat
    /fixture/profile-cold /fixture/termsense /fixture/model.tsmodel "$1" /fixture/stderr mixed 240
    cat /sys/fs/cgroup/cpu.stat
  ' profile "$model_sha256"
```

Use `isolated` for the inference-only control and quota/period `1000/2000` for the short-period run. The benchmark executable needs no Python or C compiler at runtime. The shipped TermSense executable remains native Rust.

Portable baseline SHA-256 `929bf79a1234acb35659974f0e4eb92ee16adf405820fc6b25794dd1e02b0f1e`. Portable optimized SHA-256 `b72b495f861c9e27f5b3acf25621798d17178ffcbb393bb4fc1de01a99c07db9`. Model SHA-256 `975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1`.

The 1,021-case synthetic Python/Rust suite had zero parity failures and maximum score delta `5.350530680736654e-07`. Comparison to the previous portable binary reproduced the exact CLI outputs for all 1,021 expanded fixtures, 93 legacy V1 fixtures, and 15 safety and CLI cases. The latter checked malformed flags, help, calibrated abstention, wrong digests, tampering, non-finite weights, symlink and FIFO rejection, catalog audit and retrieval. Local release readiness and all 22 Python benchmark tests passed.
