"""Necessary class admission support in an already audited dataset.

This is a count-based upper bound, not an accuracy estimate or proof that a
centroid, native candidate, or separating calibration gate will exist. Labels
may recur across partitions; source families and diagnostic features may not.
"""
from collections import Counter, defaultdict

UNKNOWN = "__unknown__"
SPLITS = ("train", "calibration", "validation")
MIN_CENTROID_TRAINING = 3
MIN_CALIBRATION_POSITIVES = 20
MIN_CALIBRATION_NEGATIVES = 60
MIN_CHALLENGING_NEGATIVES = 10
TARGET_KNOWN_ACCURACY = .95


def class_support(rows):
    counts = {part: Counter() for part in SPLITS}
    groups = {part: defaultdict(set) for part in SPLITS}
    labels = set()
    for row in rows:
        part, label = row["split"], row["expected"]
        counts[part][label] += 1
        groups[part][label].add(row["group"])
        if label != UNKNOWN:
            labels.add(label)

    calibration_total = sum(counts["calibration"].values())
    per_class = {}
    possible = []
    for label in sorted(labels):
        partitions = {
            part: dict(positive_observations=counts[part][label], source_groups=len(groups[part][label]))
            for part in SPLITS
        }
        negative_groups = set().union(*(source_groups for other, source_groups in groups["calibration"].items()
                                        if other != label))
        negatives = calibration_total - counts["calibration"][label]
        partitions["calibration"].update(negative_observations=negatives,
                                          negative_source_groups=len(negative_groups))
        missing = []
        if counts["train"][label] < MIN_CENTROID_TRAINING:
            missing.append(f"training_observations_below_{MIN_CENTROID_TRAINING}")
        if counts["calibration"][label] < MIN_CALIBRATION_POSITIVES:
            missing.append(f"calibration_positives_below_{MIN_CALIBRATION_POSITIVES}")
        if negatives < MIN_CALIBRATION_NEGATIVES:
            missing.append(f"calibration_negatives_below_{MIN_CALIBRATION_NEGATIVES}")
        if not missing:
            possible.append(label)
        per_class[label] = dict(partitions=partitions, missing_requirements=missing,
                                potential_centroid_support=counts["train"][label] >= MIN_CENTROID_TRAINING,
                                structurally_calibratable=not missing)

    known = sum(count for label, count in counts["validation"].items() if label != UNKNOWN)
    supported = sum(counts["validation"][label] for label in possible)
    upper_bound = supported / known if known else None
    blockers = []
    if not possible:
        blockers.append("no_class_with_training_and_calibration_support")
    if upper_bound is not None and upper_bound < TARGET_KNOWN_ACCURACY:
        blockers.append("class_support_known_accuracy_below_target")
    return dict(
        requirements=dict(training_observations_per_centroid=MIN_CENTROID_TRAINING,
                          calibration_positives_per_class=MIN_CALIBRATION_POSITIVES,
                          calibration_negatives_per_class=MIN_CALIBRATION_NEGATIVES,
                          native_challenging_negatives_per_class=MIN_CHALLENGING_NEGATIVES),
        per_class=per_class, structurally_calibratable_labels=possible, has_calibratable_class=bool(possible),
        known_validation_observations=known, structurally_supported_validation_observations=supported,
        max_known_accuracy_from_class_support=upper_bound,
        known_accuracy_target=TARGET_KNOWN_ACCURACY,
        known_accuracy_target_structurally_possible=upper_bound is not None and upper_bound >= TARGET_KNOWN_ACCURACY,
        blockers=blockers,
        runtime_evidence_required=["nonzero_training_centroid", "native_consensus_eligible_positive",
                                   "native_consensus_eligible_challenging_negatives", "separating_calibration_thresholds"],
        limitation="Necessary sample support only; native eligibility and hard-negative evidence remain unmeasured.",
    )
