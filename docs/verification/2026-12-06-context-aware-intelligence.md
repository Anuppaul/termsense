# Context-aware diagnostic interpretation

Baseline `c47c92849fbcb69506e0f4e9fd2c6b6c522ffd9b` scored 57 of 70 known cases and rejected all 62 unknowns on its prior controlled holdout. Six known failures came from dangling unit links, six from an ambiguous block-device inventory error, and one from a Bash indirect expansion. That scored holdout remains development evidence.

The new typed parser recognizes the unit-file, storage inventory and shell variable diagnostic forms. Systemd links and block-device operands are checked only when a single unresolved assertion names the same object as the recorded arguments and the caller explicitly authorizes a directory. Descriptor-based lookups bound the scope. A missing device and a present regular file support different conclusions. A dangling unit target and a resolved unit link likewise have different effects. Reports preserve the original observed symptom, distinguish contrary current evidence, and leave cause confirmation false. The inspection opens metadata descriptors only. [Linux scoped path resolution](https://man7.org/linux/man-pages/man2/openat2.2.html)

`TERMSENSE_EXPERIMENTAL=1 TERMSENSE_INTERPRET=1` selects model-free experimental terminal interpretation. `TERMSENSE_CONTEXT_ROOT` is optional and authorizes exactly the same metadata check as the CLI. Standard terminal capture and the prior experimental neural interfaces remain compatible. Focused tests exercised native stdout, stderr, exit status, success silence, symlink escape rejection, mismatched operands and current-state contradictions. The normal capture suite covered signal behavior and interactive passthrough. [Usage](../evidence-analysis.md#authorize-a-current-metadata-observation)

## Frozen live controlled holdout

The fresh Debian 12 holdout contains 125 real failures, 64 known and 61 unknown, from 26 independent fixture families across all 12 required domains. The SHA-256 pin is `29db9b49338f6831299b4bbc262821c180ccd061b404bb3a0c5c6f3412962f9a`. The evaluator verifies separation from both earlier scored corpora by family, normalized stderr and model feature vectors. It replays each genuine failure in an offline unprivileged container, checks the frozen evidence before diagnosis, and scores both modes while fixture state still exists.

| Mode | Known correct | Known wrong | Known abstained | Unknown accepted | Overall abstained |
| --- | ---: | ---: | ---: | ---: | ---: |
| Baseline | 48/64 (75.00%) | 0 | 16 | 0/61 | 77/125 |
| Stderr only | 54/64 (84.38%) | 0 | 10 | 0/61 | 71/125 |
| Authorized context | 59/64 (92.19%) | 0 | 5 | 0/61 | 66/125 |

Context recovered five known diagnoses, with no regressions. Authorization was supplied for 22 cases and the engine reported 11 current observations, including contrary evidence from present operands. All modes rejected all 61 unknown cases. The evaluator recorded zero unsupported cause confirmations, repairs, or production overrides. The 92.19% known-accuracy result leaves the 95% gate unmet. The evaluated holdout remains frozen as measured evidence.

| Domain | Known | Unknown | Baseline correct | Stderr-only correct | Context correct |
| --- | ---: | ---: | ---: | ---: | ---: |
| networking | 5 | 5 | 5 | 5 | 5 |
| python | 6 | 6 | 6 | 6 | 6 |
| git | 4 | 5 | 4 | 4 | 4 |
| nodejs | 5 | 5 | 5 | 5 | 5 |
| package_managers | 5 | 5 | 5 | 5 | 5 |
| containers | 5 | 5 | 5 | 5 | 5 |
| filesystem | 5 | 5 | 5 | 5 | 5 |
| rust_build | 5 | 5 | 5 | 5 | 5 |
| systemd | 6 | 5 | 2 | 3 | 6 |
| shell | 9 | 4 | 2 | 7 | 7 |
| storage | 5 | 6 | 0 | 0 | 2 |
| hardware_security | 4 | 5 | 4 | 4 | 4 |

The remaining abstentions were a Bash syntax report with competing lines, one unsupported Bash builtin option failure, a symlink operand that the storage checker refused to follow, and two storage invocations whose output-format options fell outside the bounded operand parser. The evaluator's 22 authorized case subprocess timings were 1.823 ms stderr-only P95 and 2.369 ms contextual P95. These are replay timings. The quota-constrained matched benchmark appears below.

The field queue remains 349 pending with zero human approvals. Real-world accuracy is unmeasured. The core-only release decision and publisher signing still require owner authorization, an authorized Ed25519 key, and independent public-key fingerprint confirmation.

## Runtime verification

The final portable standard binary SHA-256 is `5450cda3f828b05582acd98980a627f99abe4505969b4077c6de82debdb1603a`. A real offline Ubuntu 24.04 terminal smoke test confirmed the authorized context path on an absent `lsblk` operand. Captured stdout matched the unwrapped invocation byte-for-byte. Captured stderr started with the exact native stderr and then included the diagnostic. Both invocations returned status 32.

The matched stress workloads used identical real `lsblk` stderr and arguments with the existing deterministic, launch and capture co-work. They ran offline on one logical CPU with a 50% quota and 128 MiB memory. Each scheduler setting had two fresh 5,000-cycle repeats per mode. No OOM occurred. Peak cgroup memory was 5,947,392 bytes. The 100 ms quota produced roughly 51.2 ms P99 tails under throttling.

| Mode | 100 ms period P95 | 2 ms period P95 |
| --- | ---: | ---: |
| Stderr only | 1.502 / 1.388 ms | 3.991 / 3.810 ms |
| Authorized context | 1.469 / 1.561 ms | 3.625 / 3.541 ms |

Matched authorized runs added 16.568 µs mean child CPU overall. That includes metadata, decision and output work. Wall-clock differences include scheduling variation. All measured P95s met the designated 5 ms target.

The 7,150 legacy compatibility checks found zero stdout, stderr or exit-status differences. Standard and embedded local suites passed 248 Rust tests each, with four default ignores each. All 70 Python tooling tests passed. Formatting, Clippy with warnings denied, release readiness, RustSec and embedded security checks passed. The portable standard package contained 5,973,778 installed regular-file bytes. The embedded test build reported 6,532,588 installed payload bytes.
