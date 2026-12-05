# Sustained embedded inference on half a CPU

The runtime at `d54fd39f727b73ac53deca406c7a0680aeef927b` passed the 5 ms P95 target in both independent uninstrumented repeats of both scheduler profiles. Each run completed 5,000 inference samples with zero OOM events. The regression investigation found persistent quota-driven tail latency and no progressive latency rise during the regenerated runs. These measurements support keeping the existing runtime code.

## Environment and method

The existing mixed profiler used one fresh deterministic process, one embedded inference process, one direct launch control and one successful capture per cycle. The profiling container ran offline on Ubuntu 24.04 image `sha256:261d8cb462e9e7dba34577fd5e443220b1d9cc650157958bbab4523a5c5124e2`, with 128 MiB memory, a 32-process limit and a 50% quota on logical CPU 4. The host used an AMD Ryzen 7 5700X and kernel `7.0.0-44-generic`. Each repeat used a fresh container. Profile order was reversed on the second repeat. The executable SHA-256 was `f645299e3072dbe92e08597eb1dec28675504e17e124d737651388c1ef963c31` and the trained experimental model SHA-256 was `975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1`.

The uninstrumented invocation was `/profile /termsense --embedded "$model_sha256" /fixture mixed 5000`. The fixture contained `fatal: not a git repository (or any parent): .git` and a newline. The second measurement series added the existing `--resources` option for stage and resource attribution. It changes instrumentation work and is exploratory.

## Inference measurements

Times are in milliseconds except total throttled duration, which is in seconds. The paired residual subtracts child user and system CPU time from the same sample's wall time. It can include launcher wake-up and other delay.

| Mode | Period | Repeat | Wall P50 | Wall P95 | Wall P99 | Maximum | Child CPU P95 | Child runqueue P95 | Paired residual P95 | Throttled periods | Throttled seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Gate | 100 ms | 1 | 1.117 | 1.341 | 50.901 | 51.518 | 1.209 | 0.066 | 0.125 | 439/439 | 21.743 |
| Gate | 100 ms | 2 | 1.105 | 1.337 | 50.791 | 51.356 | 1.182 | 0.064 | 0.128 | 435/435 | 21.558 |
| Gate | 2 ms | 1 | 2.278 | 3.989 | 3.998 | 7.821 | 1.210 | 1.310 | 2.879 | 22,152/22,239 | 21.866 |
| Gate | 2 ms | 2 | 2.193 | 3.203 | 3.988 | 4.831 | 1.156 | 1.145 | 2.140 | 21,734/21,763 | 21.563 |
| Resources | 100 ms | 1 | 1.121 | 1.387 | 50.870 | 51.794 | 1.251 | 0.072 | 0.136 | 455/455 | 22.556 |
| Resources | 100 ms | 2 | 1.118 | 1.359 | 51.028 | 51.486 | 1.224 | 0.077 | 0.140 | 454/454 | 22.510 |
| Resources | 2 ms | 1 | 1.955 | 3.409 | 3.666 | 7.698 | 1.216 | 1.238 | 2.299 | 22,938/23,018 | 22.767 |
| Resources | 2 ms | 2 | 1.997 | 3.717 | 3.952 | 5.721 | 1.206 | 1.566 | 2.634 | 22,725/22,755 | 22.573 |

| Mode and period | Repeat 1 P95 by consecutive 1,000-inference window | Repeat 2 |
| --- | --- | --- |
| Gate, 100 ms | 1.421 / 1.316 / 1.282 / 1.335 / 1.329 | 1.318 / 1.271 / 1.324 / 1.337 / 1.433 |
| Gate, 2 ms | 3.989 / 3.989 / 3.990 / 3.989 / 3.990 | 3.265 / 3.204 / 3.210 / 3.187 / 3.189 |
| Resources, 100 ms | 1.445 / 1.388 / 1.262 / 1.413 / 1.367 | 1.352 / 1.354 / 1.397 / 1.341 / 1.351 |
| Resources, 2 ms | 3.410 / 3.410 / 3.435 / 3.389 / 3.398 | 3.694 / 3.738 / 3.714 / 3.747 / 3.705 |

## Attribution

- The uninstrumented cgroup consumed 4.35–4.44 ms CPU per mixed cycle and exhausted its quota in 99.6–100% of periods. In the slowest 1% of 100 ms samples, median child CPU remained 1.10–1.12 ms while median child runqueue delay reached 49.83–49.86 ms. This matches the approximately 50 ms unavailable after each exhausted quota. At 2 ms, the smaller quota increased typical scheduling delay and shortened the quota-related tail.
- The stage measurements attributed about 0.47 ms mean child CPU to the direct launch control, 0.98–0.99 ms to deterministic analysis, 1.08–1.09 ms to inference and 1.57–1.61 ms to successful capture. Launcher work averaged about 0.10 ms per stage. Inference used roughly 0.29–0.31 ms user CPU and 0.77–0.79 ms system CPU. This measures whole processes, so inference-versus-control deltas include differences in startup and code paths.
- Inference minor-fault P95 was 175–176 per process, and major-fault P95 was zero. The maximum major-fault count was one. Voluntary context-switch P95 was one and involuntary P95 was one or two. Each sample opened a fresh process, so warmed filesystem cache can coexist with minor mapping faults. The embedded loader borrows compile-time bytes and looks up the active embedding rows. Hardware cache events were unavailable under the host's perf permissions, so these measurements leave cache-miss attribution open.
- Sampled CPU frequency was 3.29–3.38 GHz and package temperature was 31.5–38.5 °C. The SMT sibling averaged low utilization. The windowed results and CPU counters showed no sustained slowdown or thermal frequency decline. Host monitoring was sampled out of band and cannot identify the source of every short contention spike.

The older resource-profile result of 14.401 ms P95 at 2 ms did not recur. Its original raw files were unavailable, so the regenerated observations cannot establish the exact cause of that earlier result. The fresh instrumented runs measured 3.409 and 3.717 ms at 2 ms, with modest extra CPU work. The confirmed limit is that quota exhaustion can still add scheduler delay, including roughly 50 ms tails in the 100 ms profile. The measured gate pass applies to this environment and workload.
