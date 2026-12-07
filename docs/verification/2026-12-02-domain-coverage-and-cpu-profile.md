# Validation coverage and CPU quota profile

Date 2026-12-02 (Asia/Kolkata). Runtime baseline `9ad9de2`.

## Field review

The 240-candidate calibration and validation proposal remains frozen. A [separate expansion seed](../../benchmarks/diagnosis/data/public-field-expansion.json) adds five candidates from five tools and domains: Python, Git, APT, Cargo and Podman. The original and expansion seeds have 245 distinct source URLs and normalized program/diagnostic pairs. All five expansion decisions are pending. Upstream reports provide the diagnostic and Linux context. The reviewer still needs to confirm process-status attribution where an enclosing build or child process reports the status.

The native validation report now includes known accuracy and unknown false acceptance by reviewed domain, along with source counts for each partition. An engine-wide scope pass requires known and unknown cases and at least two declared source incidents in every validation domain. It also requires all validation rows to have a domain. Group identifiers linked by a shared report URL count as one incident. The report tracks 100 reviewed observations per domain as a collection target across partitions.

Running the native validation entry point on the existing reviewed split returned exit status 2. All four sample-count requirements and the domain-scope requirement are open. The split contains zero approved rows and the report has null metrics.

## Constrained cold inference

The portable amd64 runtime ran offline in Debian 12 containers, pinned to one logical CPU with 128 MiB of memory. Each container ran 240 cycles of deterministic analysis, cold expanded inference, a process-launch control and successful command capture. All values in the timing columns are nearest-rank P95 values over the 240 expanded-inference samples in that profile.

| CPU quota / period | Wall clock | Process CPU | Paired wall minus CPU | Child run-queue wait | Cgroup throttled periods | Cgroup throttled time |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 100 ms / 100 ms | 3.151 ms | 3.070 ms | 0.083 ms | 0.030 ms | 1/17 | 0.017 ms |
| 50 ms / 100 ms | 52.561 ms | 3.169 ms | 49.498 ms | 0.071 ms | 34/34 | 1,674.650 ms |
| 1 ms / 2 ms | 7.958 ms | 3.088 ms | 4.947 ms | 3.699 ms | 1,699/1,703 | 1,693.990 ms |

Wall time spans process launch through observed child exit. Process CPU sums user and kernel time from `wait4`. The paired residual is calculated for each sample before taking the percentile. It includes time outside active child computation, including launcher scheduling and exit observation. Child run-queue wait comes from `/proc/<pid>/schedstat` and captures part of that residual. One default-quota sample recorded 53.694 ms wall, 3.200 ms of child CPU and 50.441 ms of child run-queue wait. Throttled periods and time come from cgroup v2 `cpu.stat` for the entire mixed workload.

The default-period half-CPU tail is consistent with quota throttling. Shortening the period reduced the wall-clock tail to 7.958 ms. Both half-CPU profiles missed the strict 5 ms wall-clock gate. This run measured the existing runtime. It leaves model loading and CPU hot-path optimization open.

The [raw sample log](2026-12-02-half-cpu-profile.jsonl) has one quota and counter record per profile followed by its 240 inference samples. The runtime SHA-256 was `929bf79a1234acb35659974f0e4eb92ee16adf405820fc6b25794dd1e02b0f1e` and the model SHA-256 was `975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1`.
