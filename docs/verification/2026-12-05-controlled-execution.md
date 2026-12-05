# Controlled Linux execution validation

The diagnostic runtime is the verified baseline `a75de96e4be1f79d4821e6cddde6c43f8baa60e0`. This run adds an evidence collection path to the existing dataset, trainer, calibration and native validation workflow. See the [deterministic release and signing handoff](../release-completion-handoff.md) for the separately staged core artifacts.

## Frozen evidence

Debian 12 fixture workers ran with loopback-only networking, a read-only root, a non-root UID and no Linux capabilities. They recorded genuine command stderr and exit status alongside the checked fixture conditions, executable identity, arguments, package versions and checksums. The collector executed 471 cases and retained 468 from 74 fixture families after removing three same-partition duplicates. The collection report retains those three executions.

The audited dataset SHA-256 was `7169a65ca7c7cbb3469c7ddf48877809fcef2c56badee1066854b551252efbdd`. The pin was recorded before training. The audit passed the 60-known and 60-unknown minima for each of calibration and validation and the existing held-out coverage gate. Fixture families, normalized stderr and model feature vectors cannot cross partitions. The training pass excludes authored examples that collide with calibration or validation text or features.

| Partition | Known | Unknown | Fixture families |
| --- | ---: | ---: | ---: |
| Training | 58 | 71 | 24 |
| Calibration | 109 | 75 | 23 |
| Held-out validation | 78 | 77 | 27 |

The field-review queue contains 349 pending observations and zero human approvals. The controlled cases did not enter that queue, and field accuracy remains unmeasured. The held-out fixtures in this run become evaluated evidence once scored. Model work informed by these observations needs a new untouched holdout.

## Training, calibration and holdout outcome

The 20-epoch training run used 129 controlled training observations plus 1,938 eligible authored training rows. The model SHA-256 is `d9860f863870ecd354210821f61373ba1a633828d220162562ea5bbdd063fc3f`. Calibration and validation used the same embedded executable SHA-256 `9920e83c7d102fdfa948a616822de4aa25f4fcd2d8dc01aaa8f7589811c6359d`.

Training provided 7 centroids. None of the 11 labels with calibration positives had a controlled training centroid or eligible challenging negatives. Only the HTTP error label reached 20 calibration positives. The existing class-admission rules therefore admitted zero classes. The validator scored all 155 held-out cases and exited 2 with `no_calibrated_classes`. The model missed the 95% known-accuracy target.

| Metric | Held-out result |
| --- | ---: |
| Known accuracy | 0/78 (0%) |
| Unknown false acceptance | 0/77 (0%) |
| Incorrect accepted classification | 0/155 (0%) |
| Abstention | 155/155 (100%) |

Every domain had 0% known accuracy, 0% unknown false acceptance and 100% abstention. These rates describe an all-abstaining runtime. Raw top label agreed on 27 known cases, returned another known label on 42, and returned unknown or no label on 9. Native consensus withheld 100 cases without an asserted signature, 29 for disagreement, and one below its thresholds. The remaining 25 abstained because class calibration was unavailable. Changes to admission thresholds would skip the missing evidence. This run leaves the runtime and admission rules frozen.

| Held-out domain | Known | Unknown | Fixture families |
| --- | ---: | ---: | ---: |
| Networking | 3 | 1 | 2 |
| Python | 8 | 8 | 2 |
| Git | 8 | 8 | 2 |
| Node.js | 3 | 7 | 4 |
| Package managers | 8 | 8 | 2 |
| Containers | 3 | 3 | 2 |
| Filesystem | 8 | 8 | 2 |
| Rust and build | 8 | 8 | 2 |
| Systemd | 5 | 2 | 3 |
| Shell | 8 | 8 | 2 |
| Storage | 8 | 8 | 2 |
| Hardware and security | 8 | 8 | 2 |

## Artifact identity

The full dataset, collection audit, training, calibration and native outcome reports remain in the run's staging directory on the validation host. The embedded package carries the new model identity and remains experimental. Its installed payload is 6,423,014 bytes.

| Staged file | SHA-256 |
| --- | --- |
| `calibration.json` | `f164e86499ed66036977ae37031924c0530642b4166989fee8054d31d35f7959` |
| `validation.json` | `bc2dbd6ec0b1a0e316c98892944bf43fb2a9c32836427cf59b6e6ca3718e82a2` |
| `model-identity.json` | `dccec4b426ee6e616e83f22c5aa7aabc16477438f4c3346bc2322c5196631276` |
| `termsense-embedded_0.2.0-rc.1_amd64.deb` | `5b09ce7098db60bcf3617419838b0efb3c66594a06a187fab003868cc9580972` |
| `termsense-embedded_0.2.0-rc.1_amd64.tar.gz` | `3c9724544ba5a38a8f3d772732eea0ef04cf829e22ebb3184082bfb804616154` |
