# Controlled accuracy closure

Baseline source `a9a3b724cf9e4016687e8866be8851009be188c7` scored 59/64 known and 0/61 unknown false acceptances on its contextual holdout. The five abstentions were isolated to a Bash syntax source echo, a Bash builtin option error, a dangling device alias, and two valid `lsblk` output-option forms.

The structured path now ignores an immediately related quoted Bash source echo on the same source location while retaining distinct conflicts. It distinguishes invalid builtin options from missing option arguments and retains separate syntax and variable-reference diagnoses. Storage recognizes bounded in-scope leaf-link chains through pinned metadata descriptors. It distinguishes a dangling alias from a regular file and withholds loops, traversal, magic links, escapes and ambiguous path changes. Device contents remain outside the inspection contract. The argument parser consumes supported output-option values before selecting the unique stderr-matching operand. Reporting-option behavior was exercised on util-linux 2.38.1 and 2.39.3. [Option specification](https://man7.org/linux/man-pages/man8/lsblk.8.html) · [Scoped resolution API](https://man7.org/linux/man-pages/man2/openat2.2.html)

The previously scored 125-row holdout was used as development regression evidence only. Replay with the final candidate diagnosed 64/64 known cases and rejected 61/61 unknowns, recovering the five historical misses.

## Fresh controlled holdout

The frozen cohort contains 131 genuine failures across 25 independent fixture families and all 12 domains. It is disjoint by family, normalized stderr and model features from the three prior scored datasets. The evaluator verified the frozen evidence and diagnosed both modes while authorized fixture state still existed. The dataset SHA-256 is `613b5f364391a95cae34473258df9bb72acc35d7b58f61bcc5254b6027a9a50e`. The candidate portable binary SHA-256 is `1c9204ebac173b28220b5d99eeb05e33da1582b613fbb3cc08c43c34109b9a58`.

| Same fresh holdout | Known correct | Known wrong | Known abstained | Unknown accepted |
| --- | ---: | ---: | ---: | ---: |
| Baseline stderr only | 49/68 | 0 | 19/68 | 0/63 |
| Candidate stderr only | 59/68 | 0 | 9/68 | 0/63 |
| Candidate authorized context | 68/68 | 0 | 0/68 | 0/63 |

Authorized context recovered seven dangling-device cases and two dangling-unit cases without a regression. The evaluator recorded zero unsupported cause confirmations, automatic repairs, and production overrides. The controlled numerical, coverage and safety gates passed.

| Domain | Known correct with context | Unknown rejected |
| --- | ---: | ---: |
| Networking | 5/5 | 5/5 |
| Python | 5/5 | 5/5 |
| Git | 5/5 | 5/5 |
| Node.js | 5/5 | 5/5 |
| Package managers | 5/5 | 5/5 |
| Containers | 5/5 | 5/5 |
| Filesystem | 5/5 | 5/5 |
| Rust and build | 5/5 | 5/5 |
| Systemd | 5/5 | 5/5 |
| Shell | 11/11 | 6/6 |
| Storage | 7/7 | 7/7 |
| Hardware and security | 5/5 | 5/5 |

## Runtime and package verification

On the designated offline matched workload, both modes ran 5,000 mixed cycles per repeat with one logical CPU at 50% quota and 128 MiB RAM. All eight repeats finished without OOM. The 100 ms profile still had about 51.2 ms P99 under quota throttling.

| Mode | 100 ms P95 | 2 ms P95 |
| --- | ---: | ---: |
| Stderr only | 1.425 / 1.331 ms | 3.746 / 3.647 ms |
| Authorized context | 1.402 / 1.354 ms | 3.531 / 3.667 ms |

Context added 17.067 µs mean child CPU across matched runs, including inspection, decision and output work. The 7,150 legacy comparisons had zero stdout, stderr or exit-status differences. The portable package contained 5,961,354 installed regular-file bytes. Ubuntu 24.04 and Debian 12 passed offline installation, execution and purge.

Formatting, Clippy, release readiness, RustSec, 250 Rust tests in each build configuration, and 71 Python tooling tests passed. Four unrelated Rust tests were ignored by default in each configuration. Context escape guards, terminal status and signal handling, and embedded security regression checks passed.

The independent field queue remains at 349 pending with zero human approvals. Publisher signing and owner authorization remain release requirements. Neural training and calibration were outside this closure batch.
