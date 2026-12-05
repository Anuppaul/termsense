# Structured diagnostic intelligence verification

The comparison baseline is `1951e8e38edb10f72e15300bffbc99c7f4d817c8`. The new `interpret` path reads program-owned diagnostic forms, preserves line references, then checks scope and contradictions before proposing a symptom. It reuses the draft catalog for candidate causes and manual checks, and the earlier evidence analysis as a bounded fallback. Existing terminal capture and production selection remain separate. See [command and report usage](../evidence-analysis.md#experimental-structured-interpretation).

## Failure mechanism

On the previously scored development set, baseline catalog evidence missed fixture outcomes whose format was genuine but outside the existing signature matcher. Observed categories included compiler borrow diagnostics with a different diagnostic identifier, Git object-name errors, corrupt archives and filesystem metadata, Docker mount-option errors, and Node package parser errors. The structured path supports program-owned identifiers, exception headers, and constrained diagnostic forms without requiring the development fixture's exact message.

On those 78 previously scored known observations, catalog evidence selected 54 correct, one incorrect, and abstained on 23. The frozen structured implementation selected 77 correct and abstained on one. All 77 development unknowns were rejected by both. These development numbers were available during implementation.

## Untouched controlled holdout

The evaluator froze 132 observations from 26 fixture families across 12 domains, including 70 known and 62 unknown cases. Opaque scratch paths kept descriptive fixture-family names out of file paths in stderr. The array SHA-256 is `ad975e5bee419b8f00180f8e758ab36119a5292d384b3151c0b519b04299f186`. The comparison checks family, normalized text, and model features against prior laboratory observations and verifies disjointness from the authenticated neural reference's authored training corpus.

The separate 524-observation support dataset provides useful shared counts for four labels and meets aggregate and domain coverage. Its structural ceiling is 24/70 (34.29%) for the known holdout under the existing supervised gate. The experiment therefore compares optional assistance from the authenticated existing research model without retraining on the structurally insufficient split. Any future tuning using this comparison needs a fresh holdout.

The independent field queue still has 349 pending cases and zero human approvals. Real-world accuracy remains unmeasured. The existing [deterministic release and publisher handoff](../release-completion-handoff.md) remains separate.

## Frozen comparison

Known accuracy uses all expected known observations. Unknown rejection is abstention on an unknown case. Both prerequisites for the model-free evaluation were met. The known accuracy target was missed, so this holdout does not support experimental promotion.

| Architecture | Known correct | Known wrong | Known abstained | Unknown accepted | Unknown rejected | Overall abstained |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A. Deterministic core | 25/70 (35.71%) | 0 | 45 | 3/62 | 59/62 | 104/132 |
| B. Catalog evidence | 48/70 (68.57%) | 0 | 22 | 2/62 | 60/62 | 82/132 |
| C. Structured model-free | 57/70 (81.43%) | 0 | 13 | 0/62 | 62/62 | 75/132 |
| D. Structured plus optional neural | 57/70 (81.43%) | 0 | 13 | 0/62 | 62/62 | 75/132 |

The structured path improved known accuracy by 12.86 percentage points over B without an unknown false acceptance. The 13 abstentions comprised six systemd dangling-unit link failures, six storage inventory failures where stderr did not say whether a regular file was present or the block device was absent, and one unsupported shell indirect-expansion failure. The comparison observed zero unsupported cause confirmations, automatic repairs, production overrides, or leakage. The evaluated holdout is preserved as history and has not been used to tune the implementation.

D evaluated the authenticated model on all 132 inputs. Existing calibration admitted zero classes and D changed zero decisions. Host process-start-inclusive P95 increased from 2.632 ms to 3.439 ms in this trial. The default structured path therefore remains model-free. This comparison establishes no benefit from the available calibrated model path.

| Domain | Known | Unknown | A correct | B correct | C correct | D correct | C unknown accepted |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| networking | 6 | 4 | 0 | 6 | 6 | 6 | 0 |
| python | 6 | 5 | 6 | 6 | 6 | 6 | 0 |
| git | 6 | 5 | 6 | 6 | 6 | 6 | 0 |
| nodejs | 6 | 5 | 6 | 6 | 6 | 6 | 0 |
| package_managers | 6 | 5 | 0 | 0 | 6 | 6 | 0 |
| containers | 4 | 7 | 1 | 1 | 4 | 4 | 0 |
| filesystem | 6 | 5 | 0 | 6 | 6 | 6 | 0 |
| rust_build | 6 | 6 | 0 | 6 | 6 | 6 | 0 |
| systemd | 6 | 5 | 0 | 0 | 0 | 0 | 0 |
| shell | 6 | 5 | 0 | 5 | 5 | 5 | 0 |
| storage | 6 | 5 | 0 | 0 | 0 | 0 | 0 |
| hardware_security | 6 | 5 | 6 | 6 | 6 | 6 | 0 |

The comparison JSON records every outcome, per-category accuracy, all per-domain rates, model provenance, scores withheld by optional assistance, and failure reasons.

## Performance and regression checks

The existing mixed profiler used one logical CPU with a 50% quota, 128 MiB memory, and offline Ubuntu 24.04. Both compiled paths ran 5,000 measurement cycles per repeat with two independent repeats per scheduler setting. Each P95 was below 5 ms. Zero runs crashed or encountered OOM. The 100 ms quota still produced roughly 51 ms P99 tails.

| Measured command | 100 ms period P95 | 2 ms period P95 |
| --- | ---: | ---: |
| Legacy embedded inference | 1.449 / 1.461 ms | 3.992 / 3.990 ms |
| Model-free interpretation | 1.411 / 1.491 ms | 3.390 / 3.459 ms |

Standard and embedded local suites each passed 243 Rust tests, with four default ignores per configuration. All 66 Python tests passed. Formatting, Clippy with warnings denied, release readiness, and RustSec audit passed. Compatibility checks found zero stdout, stderr or exit-status differences in 7,150 paired checks. Trained embedded/external parity passed on 1,021 authored cases.

## Format references

- [Rust compiler error code index](https://doc.rust-lang.org/error_codes/error-index.html)
- [Python built-in exceptions](https://docs.python.org/3/library/exceptions.html)
- [Node.js error identifiers](https://nodejs.org/api/errors.html)
- [curl error codes](https://curl.se/libcurl/c/libcurl-errors.html)
