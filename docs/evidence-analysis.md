# Evidence analysis and supervised class support

## Experimental structured interpretation

Use `interpret` to select a possible diagnostic symptom from program-owned evidence and receive an inspection requirement.

```sh
printf '%s\n' 'error[E0597]: borrowed value does not live long enough' |
  termsense interpret rustc --status 1
```

The command parses typed compiler, runtime, network and operating-system diagnostics and checks executable scope. The output gives the selected `diagnostic`, observed identifiers and one-based source lines, candidate causes, missing evidence, and the inspection required to establish a cause. Related traceback exceptions, conflicting asserted errors, incomplete capture, and unsupported known diagnostic formats can lead to abstention. When no typed assertion is present, the existing catalog and deterministic evidence supply a bounded, scope-checked fallback. The report omits raw stderr.

Supply one `--arg=<value>` per recorded argument when it is available. Arguments may identify a context such as a user systemd manager or an isolated Python interpreter. They are never executed. `--memory PATH` can attach reviewed local references for a selected diagnostic. References do not determine the candidate or establish a cause.

`interpret` runs model-free by default. To compare optional neural assistance, supply `--embedded` or `--model PATH` with `--sha256`, `--calibration`, and `--calibration-sha256`. That path preserves the existing expanded-model input, consensus, and calibration checks. A calibrated candidate can corroborate a symptom or cause abstention on disagreement. A withheld neural decision leaves the structured decision available. No neural candidate can create a diagnosis without structured support.

The command is experimental and separate from terminal capture and production diagnosis. The verification requirement is a manual inspection description. The command runs no subprocess, network request, or repair.

### Authorize a current metadata observation

Add `--context-root /absolute/directory` to authorize a check for the unresolved operand named in both stderr and the recorded arguments. The CLI inspects one asserted absolute `lsblk` operand under the nominated directory, or one named unit from a supported `systemctl --root` unit-file operation using that same root. Unit inspection is limited to the root's `etc/systemd/system` tree and checks the nominated link and its in-root target. Storage checks distinguish a missing operand, a dangling link, a regular file, a block device, other file types and inconclusive access. The bounded argument parser accepts supported output options, their values, combined short flags, an end-of-options marker and multiple operands. Inspection still requires a unique match to the single operand asserted in stderr. Context can support a diagnosis or contradict a missing-resource hypothesis.

The check uses descriptor-based Linux metadata operations and does not read file contents. Root authorization rejects the filesystem root, symlink ancestors and ambiguous operands. Scoped lookups disallow mount crossings and magic links. Storage recognizes chains of up to eight final-component symbolic links inside the nominated directory. Traversal components, symlink ancestors, loops, magic links and out-of-scope targets are withheld. On a kernel where the scoped API is unavailable, the local observation is inconclusive. Filesystem metadata operations have no guaranteed wall-clock deadline. The report sets `local_observation.historical` to false and retains the unverified cause status. [Linux scoped resolution](https://man7.org/linux/man-pages/man2/openat2.2.html)

Use the same path through the shell adapters or explicit command capture:

```sh
TERMSENSE_EXPERIMENTAL=1 TERMSENSE_INTERPRET=1 TERMSENSE_CONTEXT_ROOT=/dev \
  termsense run -- lsblk /dev/example-absent
```

Omit `TERMSENSE_CONTEXT_ROOT` for stderr-only interpretation. This explicit experimental mode prints the symptom, possible diagnosis, current scoped observation and manual verification after preserving the native failure output. The ordinary capture path, successful-command silence, passthrough and signal handling keep their existing behavior.

## Offline evidence explanations

Run the explicit development command with the failed executable name, exit status, and bounded stderr:

```sh
printf '%s\n' 'error[E0308]: mismatched types' |
  termsense evidence-analyze cargo --status 101
```

The command uses the bundled diagnostic catalogs. It does not need model weights, Python, a GPU, an API key, or a network connection. It neither reads local diagnostic state nor executes the suggested verification check.

For this Rust example, the experimental hypothesis is `rust.type_mismatch`. The report identifies the matching catalog pattern and its one-based input line, possible explanations, a manual verification instruction, related issues that can be confused with the symptom, and the catalog's review and source status. The core diagnostic outcome remains visible separately.

### Report contract

| Field | Meaning |
| --- | --- |
| `schema_version` | Version of this separate evidence report; currently `1`. |
| `outcome`, `reason` | Whether the input supports a hypothesis, conflicts, or must be withheld, and why. |
| `selected_hypothesis` | A unique experimental catalog label supported by the supplied symptom; never proof of the cause. |
| `production` | Core evidence report with local context disabled. It is `null` when unsupported text prevents safe matching. Investigation commands are not generated in this mode. |
| `evidence` | At most five matching catalog entries, including their hypotheses, verification, confusable issues, review status, and line-bound assertions. |
| `assertions` | Up to eight `{line, matched_pattern}` records per entry. Patterns come from the catalog; raw stderr is not echoed. |
| `candidate_count`, `candidates_truncated` | Full candidate count and whether the visible candidate list was bounded. |
| `assertion_count`, `assertions_truncated` | Full matching-line count and truncation for each entry. |
| `relationship` | How the experimental evidence relates to the core evidence. |
| `experimental` | Always `true`. |
| `production_approved`, `production_override`, `confirmed_cause` | Always `false`. |
| Activity flags | Neural inference, subprocess execution, network use, and repair execution are all `false`. |

One asserted draft label can be selected when the core has no conflicting symptom. An identical core label is reported as `matching_symptom`. The existing narrow missing-path refinements for a missing interpreter or header are `compatible_refinement`. A draft-only match is `draft_only`; a core-only match is `core_only` without a selected experimental label. Conflicting core symptoms, conflicting draft labels, and incompatible core/draft labels produce no selected hypothesis.

Repeated text, a longer pattern, and agreement between channels derived from the same stderr do not resolve a conflict or establish independent corroboration. Truncating a long report never makes multiple candidates appear unique.

### Input limits and interpretation

The CLI accepts at most 64 KiB of UTF-8 stdin. Experimental evidence matching requires ASCII text with only newline, carriage return, and tab controls. Unsupported text, incomplete captures, ambiguous statuses, success, and expected empty `grep` nonmatches cannot produce an experimental hypothesis. Pass `--incomplete` when the capture may be truncated. Negative, quoted, historical, and documentation-only mentions do not count as asserted failures. Required phrases must occur on the same eligible line, and program scope must match.

The existing `analyze`, `retrieve`, `draft-retrieve`, `hybrid-analyze`, and `neural-expanded` interfaces retain their own contracts. In particular, evidence explanations do not admit a neural class or bypass model digest, consensus, calibration, or OOD checks. This command makes catalog evidence inspectable even when neural inference abstains; its output is not a measured AI accuracy result.

## Why the controlled calibration admitted no classes

The [controlled execution report](verification/2026-12-05-controlled-execution.md) recorded seven training centroids and eleven labels with calibration positives, with no overlap. The fixed fixture suite assigns different labels to different partitions in several domains. For example, Git trains on `git.repository_missing`, calibrates on `git.upstream_missing`, and validates on `git.reference_missing`.

The OOD calibrator builds a class centroid from that class's reviewed or controlled training observations. It then requires calibration positives for the same class. Domain-level coverage and overall sample counts cannot satisfy this per-class dependency.

Independent source incidents, fixture families, normalized messages, and model feature vectors must stay separated across partitions. A supervised label must recur across genuinely independent families when it is expected to be trained, calibrated, and evaluated. Moving previously scored held-out rows into training does not create new validation evidence.

## Class support before training

Dataset auditing now includes `class_support`. It reports each observed class's positive counts and source-group counts in training, calibration, and validation, and the size of its negative calibration pool. Necessary count requirements remain:

| Requirement | Minimum |
| --- | ---: |
| Training observations for a possible class centroid | 3 |
| Calibration positives for the same class | 20 |
| Calibration negatives for that class | 60 |
| Eligible native challenging negatives during calibration | 10 |

The first three can be checked before training. Count support does not prove that the resulting embeddings have a nonzero centroid, that the native consensus accepts a positive, that negatives actually challenge that class, or that a valid threshold separates the observations. These remaining dependencies are listed explicitly as `runtime_evidence_required`.

`max_known_accuracy_from_class_support` is a structural upper bound: the fraction of known held-out observations whose labels have the required training and calibration counts. It uses dataset labels and counts, not held-out model predictions. It is not an accuracy estimate. If only half the known held-out observations have such labels, no classifier can reach the existing 95% known-accuracy target through this admission pipeline, even with perfect predictions.

```sh
python3 benchmarks/diagnosis/independent_dataset.py audit \
  --evidence-class controlled-execution --input /absolute/path/dataset.json
```

Controlled training now exits before optimization or model artifact creation when no class has the necessary support, or when the computed upper bound is below the known-accuracy target. The error points to the class audit. Plan prospective collection with independent families sharing the intended labels, audit the evidence, and freeze the new split before training.

For a deliberately incomplete research experiment, `train_expanded.py --diagnostic-only` is available only with `--evidence-class controlled-execution`. The override is recorded in the training and calibration metadata. Both flags must be booleans and must agree; a missing flag in a legacy report means `false`. Native validation keeps a `diagnostic_only_training` blocker, so this mode cannot produce a passing validation gate.

The historical controlled fixture suite is preserved as regression evidence. Its documented zero-admission outcome is not retroactively repaired by relabeling or repartitioning the scored holdout.

## Calibration and validation explanations

Calibration reports class-specific missing prerequisites: no training centroid, too few positives or negatives, no eligible native positive, and too few eligible challenging negatives. The ten-negative condition still concerns negatives that reach the native class candidate path; it is not satisfied merely by collecting unrelated negative examples. This conservative policy remains a separate model-evaluation dependency, including when an upstream classifier rejects all negatives correctly.

Native validation now reports `stage_breakdown.known` and `stage_breakdown.unknown` separately. Each contains observation and abstention counts and the native reasons for withholding. Known examples also report correct raw top labels and correct or wrong accepted classifications. Unknown examples report false acceptances.

This distinction matters: an unknown input withheld for `no_asserted_signature` can be correct rejection. It must not be added to the count of known examples that the engine failed to diagnose. The overall metrics, per-domain metrics, and native outcome records retain their existing meaning.
