# Evidence analysis and class-support verification — 2026-12-05

Base commit: `b6660dbf6d75b4bff90d1a364447967bf012ecab` on `feat/diagnostic-core`.
The implementation in this commit was verified locally before publication to the feature branch. This report concerns code correctness and compatibility, not a new model-accuracy or release-promotion result.

## What changed

- Added `evidence-analyze PROGRAM --status STATUS [--incomplete]`. It reports bounded, line-bound experimental catalog evidence, possible explanations, verification instructions, and agreement or conflict with the existing core evidence. It performs no neural inference, local inspection, subprocess execution, network request, or repair.
- Added per-class training/calibration/validation support reporting. Controlled training fails before optimization and artifact creation when no class can be admitted from the supplied counts or when those counts cap known held-out accuracy below the existing 95% target.
- Added an explicitly recorded `--diagnostic-only` research override. Training and calibration flags must be booleans and agree; native validation cannot pass a diagnostic-only run. Legacy missing flags consistently mean `false`.
- Added known/unknown-separated native abstention accounting and class-specific calibration deficits. Existing 3/20/60/10 count requirements, native consensus thresholds, and OOD thresholds are unchanged.

The controlled fixtures' per-partition labels do not provide the shared-class support required by supervised centroid calibration. The [previous controlled report](2026-12-05-controlled-execution.md) records the resulting non-overlap between training centroids and calibration positives. The new preflight detects this dependency before expensive work. It does not relabel or repartition the already-scored data.

See [the implementation contract and usage](../evidence-analysis.md).

## Local verification

Toolchain: Rust/Cargo `1.100.1`; development Python NumPy `2.3.5`.

| Verification | Result |
| --- | --- |
| Formatting and standard release-readiness | PASS |
| Standard Rust tests | 237 passed, 0 failed, 4 intentionally ignored |
| Standard Clippy, release build, package checksums, extracted package smoke | PASS |
| Python tooling tests against the candidate release binary | 61 passed, 0 failed |
| Embedded synthetic-fixture build, Clippy and Rust tests | PASS; 237 passed, 0 failed, 4 intentionally ignored |
| External/embedded synthetic-fixture output parity, identity, standalone embedded execution | PASS |
| Wrong runtime digest and conflicting model configuration rejection | PASS |
| Repeat embedded packaging and extracted archive/binary comparison | PASS |
| Ephemeral Ed25519 test-key verification and wrong-algorithm/tamper rejection | PASS |
| Existing CLI byte and exit-status parity | 5,105 paired comparisons, 0 differences |

The four ignored Rust tests are the existing explicit-artifact warm benchmark and three opt-in live-network tests. Bash and Zsh integration ran locally; Fish was unavailable and its local integration check reported a skip. The repository CI includes Fish and the offline distribution/install matrix.

The synthetic embedded package's installed payload was **6,429,236 bytes**. This run used a zero-weight regression fixture for embedded build and packaging checks. It is not a trained-model stress run or a publisher-signed release.

Raw logs:

- [Standard release-readiness](2026-12-05-evidence-analysis-release-readiness.log)
- [Python tests](2026-12-05-evidence-analysis-python.log)
- [Embedded security, parity, packaging, and test-key checks](2026-12-05-evidence-analysis-embedded.log)
- [Verified implementation source checksums](2026-12-05-evidence-analysis-source-sha256.json)

## Regression evidence

The initial ten evidence-command tests were first executed against an untouched build of the base commit. They failed because `evidence-analyze` did not exist. The implemented command passes those tests. A further regression exposed and fixed the explanation for a core-only symptom; an API test rejects oversized input without matching a retained prefix.

The new tests cover draft-only explanations, core agreement, narrow compatible refinement, conflicting evidence, program scope, negation and historical context, same-line requirements, exact line-to-pattern provenance, privacy, input eligibility, and truncation. Full counts are retained before output bounds, so truncation never creates apparent uniqueness.

Sixteen additional Python tests cover impossible and partially supported training datasets, per-class count deficits, structural accuracy bounds, deliberate research overrides, malformed/mismatched diagnostic flags, legacy compatibility, and separate known/unknown rejection accounting. Existing leakage and native calibration regressions still pass.

Independent code review found two issues during implementation: the ambiguous core-only explanation and a validator path that ignored a calibration report's diagnostic-only flag. Both were reproduced by failing regressions and fixed before the final verification runs.

## Compatibility comparison

Both executables were built with the same local toolchain. For every case returned by `evaluate_expanded.cases()`, each command's stdout bytes, stderr bytes, and exit status were compared directly.

| Command | Authored fixture cases | Differences |
| --- | ---: | ---: |
| `retrieve` | 1,021 | 0 |
| `analyze` | 1,021 | 0 |
| `draft-retrieve` | 1,021 | 0 |
| `hybrid-analyze` without a neural artifact | 1,021 | 0 |
| `neural-expanded` with the same external artifact | 1,021 | 0 |

The neural comparison used a two-epoch authored synthetic model produced from the base commit solely for regression verification. It did not use the earlier independent controlled model or the field review queue. These authored fixtures establish compatibility, not independent accuracy.

- Baseline executable SHA-256: `879252f0a0842e0ed3c51d63d8d4ab37568c6de2d8699bcaa8251bdcb06ff129`
- Candidate standard executable SHA-256: `66189e086727463237533cc606df497133b0a2f4bd79d767932ade9eedfbc26d`
- Shared synthetic model SHA-256: `c722ceffd437af29acdb4183a115ca081a535c433d97947160918354c095ae2d`

The [machine-readable comparison](2026-12-05-evidence-analysis-parity.json) includes per-command aggregate digests and the empty difference list. Aggregate SHA-256 values frame each case ID, exit code, stdout, and stderr with an eight-byte little-endian length before hashing.

## Verification commands

From the repository root with the documented development dependencies:

```sh
bash scripts/release-readiness.sh
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s benchmarks/diagnosis -p 'test_*.py'
PYTHONDONTWRITEBYTECODE=1 bash tests/embedded_model.sh
printf '%s\n' 'error[E0308]: mismatched types' |
  target/release/termsense evidence-analyze cargo --status 101
```

To reproduce the compatibility comparison, build the base commit in a separate worktree, train a temporary authored model there with `train_expanded.py --epochs 2`, and invoke both executables on the identical `evaluate_expanded.cases()` inputs. Use the same model path/digest for both neural invocations. Pass each case's status and incomplete flag to every listed command except `retrieve`, whose existing interface accepts only the program and stdin.

No new half-CPU latency measurement, independent field-accuracy claim, publisher signing, main-branch merge, tag, or stable publication is part of this change.
