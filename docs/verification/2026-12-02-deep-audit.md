# TermSense deep verification log

Date 2026-12-02 (Asia/Kolkata). Runtime baseline `3fdcca832110d13b6b5eda03e91b93883a441beb`, version `0.2.0-rc.1`. This audit changed release automation and documentation. The measured Rust and shell sources match that baseline.

## 1. Long-duration terminal stress

Three persistent interactive PTYs ran for 600.28 seconds with private temporary profiles. Each iteration checked the output and status of a successful command, one expected path diagnosis, a different nonzero status, and a waited background process. Every session disabled its adapter and exited normally. RSS and descriptor counts were sampled at startup and every 30 seconds.

| Shell | Iterations | Expected diagnoses | Exit | Start / peak RSS, KiB | Start / peak descriptors |
| --- | ---: | ---: | ---: | ---: | ---: |
| Bash 5.3.9 | 2,397 | 2,397 | 0 | 3,896 / 4,436 | 5 / 5 |
| Zsh 5.9 | 2,389 | 2,389 | 0 | 3,988 / 4,056 | 7 / 7 |
| Fish 4.2.1 | 2,410 | 2,410 | 0 | 8,480 / 8,544 | 9 / 9 |

The steady-state samples show no sustained growth in either measure over this run. [Full PTY sample log](2026-12-02-terminal-soak.jsonl)

## 2. Low-end performance and CPU compatibility

The portable Debian 12 amd64 binary ran offline with affinity to one host logical CPU, 128 MiB memory and a 32-process limit. Each profile used 240 new processes per workload. CLI timings include launch, inference and output under normal filesystem caching. The paced profile waited 75 ms between iterations.

| CPU profile | Deterministic P95 | Expanded P50 / P95 | Direct command P95 | Explicit capture P95 | Throttled periods | Container peak |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 CPU, continuous | 1.659 ms | 3.496 / 3.649 ms | 0.831 ms | 2.260 ms | 0 / 20 | 5,140,480 B |
| 0.5 CPU, paced | 2.036 ms | 3.635 / 3.956 ms | 0.869 ms | 2.403 ms | 1 / 205 | 5,214,208 B |
| 0.5 CPU, continuous | 2.084 ms | 3.546 / 52.930 ms | 0.940 ms | 52.051 ms | 42 / 42 | 5,222,400 B |

All profiles had zero OOM events. The continuous half-CPU run missed the 5 ms expanded-inference target. The same artifact met that target when paced under the same quota and when run with one CPU. The saturated run recorded 2,062,058 µs of throttling. QEMU 10.2.1 with the Nehalem CPU model passed startup, deterministic diagnosis and pinned expanded inference. The measurements cover resource limits on the available host and emulated CPU compatibility. Physical low-end hardware timing remains unmeasured.

```text
portable sha256 d66d2f892c02bdd5da1604bfe5ffda89ec18228cfb26410b55755b1635987b33
V2 fixture sha256 975bbffb7bfc00a311e5d0f2eb787a6315e8ef81bceede5346649d215af029a1
```

## 3. Security audit

The source review traced stdin, subprocess and terminal I/O, network approval and response handling, model loading, private memory, installers, and GitHub workflow permissions. It checked the fixed executable and argument list for version probes, byte and deadline bounds, typed checks from untrusted web evidence, digest checks and local file handling.

| Check | Result |
| --- | --- |
| RustSec advisory audit | 70 locked dependencies, 0 advisories and 0 warnings at advisory DB revision `9f3c50ad6a9b0dd1c74c5a15e16df52c7e29604c`. |
| Semgrep 1.187.0 | 119 sites enumerated across process, unsafe, file-open and JSON boundaries. The custom inventory parsed and ran with zero scanner errors. The data-only Python loading rule returned zero findings. |
| Gitleaks 8.30.1 | Scanned 533 commits. All five redacted matches were reviewed as public tokenizer revision pins named `TOKENIZER_SHA`. |
| ShellCheck 0.11.0 | Four warnings reviewed. They concern the sourced Bash helper, a state label, a numeric array count and intentional scalar restoration. The Bash regression suite covers prompt restoration. |
| Bounded parser runs | 1,024 inputs across `analyze`, `diagnose`, `research-normalize` and `research-assess`. Each accepted a known-good control and all other outcomes were bounded responses or errors. |
| Solution-memory contention and recovery | 48 writes to one temporary source preserved all 48 attempts and private permissions. The first run retried three lock contentions. The standard suite passed recovery and invalid-artifact checks. |
| Offline provider failure | The lookup failed in a network-disabled container and the original Git diagnosis stayed available. |

The audit found a repository write token exposed to release build and verification steps. The previous workflow failed the local permission-policy assertion. The fixed workflow gives verification read access, scopes write access to the publishing job, and disables persistent checkout credentials. The two workflows now pin their actions by full commit SHA. The publishing job rechecks package digests after the artifact transfer. The policy assertion and actionlint 1.7.12 passed after the fix. [GitHub Actions secure use](https://docs.github.com/en/actions/reference/security/secure-use)

## 4. Architecture and release verification

| Boundary | Verified behavior |
| --- | --- |
| Shell to Rust | Direct command execution preserves argv and status. The adapter keeps bounded diagnostic evidence and supports interactive passthrough. Shell integration and PTY tests passed. |
| Reasoning to research | The deterministic path works offline. Public research requires exact approval and keeps returned evidence provisional. Offline and live provider tests exercised both paths. |
| Models and learning | Artifact digest checks and the experimental registry were verified. The packaged runtime starts without Python in Debian 12. Reviewed memory remains local. Independent model approval still requires human-reviewed evidence. |
| Package and publish | The release workflow checks main ancestry and matching Cargo version. Local artifact handoff accepted the two original package checksums and rejected an altered archive. The portable binary passed offline smoke on Ubuntu 24.04, Debian 12, Fedora 43 and Arch Linux with GLIBC 2.34 as its maximum required symbol version. The tagged publishing job remains unexercised. |

```text
Rust release-readiness suite: 210 passed, 0 failed, 4 default-ignored
Python dataset and native validation suite: 18 passed, 0 failed
Provider suite with live cases enabled: 8 passed, including 3 live cases
Interactive Bash, native Zsh, native Fish, and real TTY passthrough: PASS
Disposable installation, uninstall, and binary rollback: PASS
Portable Linux tar.gz and Debian package SHA-256: OK
Release readiness: PASS
```
