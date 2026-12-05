"""Class admission prerequisites and native abstention accounting regressions."""
import contextlib
import hashlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np

import calibrate_ood as ood
import independent_dataset as dataset
import train_expanded as training
import validate_reviewed as validation
from test_dataset_pipeline import controlled_row


def support_rows(label="git.repository_missing", *, train=3, calibration=20, validation=2):
    rows = []
    for part, count in (("train", train), ("calibration", calibration), ("validation", validation)):
        rows.extend(dict(expected=label, split=part, group=f"{label}-{part}") for _ in range(count))
    rows.extend(dict(expected=dataset.UNKNOWN, split="calibration", group="calibration-negatives")
                for _ in range(60))
    return rows


def validation_with_flags(training_flags, calibration_flags):
    """Exercise report parsing with all unrelated validation checks satisfied."""
    label = "git.repository_missing"
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        split = root / "controlled.json"
        split.write_text(json.dumps([
            controlled_row(),
            controlled_row(id="unknown-a", expected=dataset.UNKNOWN, group="unknown-family",
                           text="unknown option needs a value"),
        ]))
        pin = validation.sha256(split)
        binary = root / "native"
        binary.write_bytes(b"fixture binary")
        digest = "1" * 64
        (root / "report.json").write_text(json.dumps(dict(
            reviewed_split_sha256=pin, evidence_class=dataset.CONTROLLED, **training_flags)))
        calibration = root / "calibration.json"
        calibration.write_text(json.dumps(dict(
            dataset_sha256=pin, model_sha256=digest, calibration_binary_sha256=validation.sha256(binary),
            evidence_class=dataset.CONTROLLED, model_mode="embedded", production_approved=False,
            gates={label: [.6, .15, .7, .6]}, **calibration_flags,
        )))
        readiness = dict(blockers=[], minimum_sample_gate_met=True,
                         class_support=dataset.class_support(support_rows()),
                         coverage={"engine_scope_gate_met": True})
        output = root / "validation.json"
        with patch.object(validation, "audit", return_value=readiness), \
             patch.object(validation, "load_model", return_value=(root, digest, None, None, {label: {"git"}})), \
             patch.object(validation, "candidate", side_effect=[
                 (label, label, "agrees", "accepted"),
                 (None, dataset.UNKNOWN, "no_asserted_signature", "consensus_withheld"),
             ]):
            status = validation.main([
                "--reviewed-split", str(split), "--dataset-sha256", pin,
                "--evidence-class", dataset.CONTROLLED, "--embedded", "--binary", str(binary),
                "--model-dir", str(root), "--calibration", str(calibration), "--output", str(output),
            ])
        return status, json.loads(output.read_text())


class ClassSupportTests(unittest.TestCase):
    def test_global_counts_and_domains_do_not_prove_class_support(self):
        labels = {}
        scopes = dataset.scopes()
        for label in sorted(scopes):
            if label != "git.repository_missing":
                labels.setdefault(dataset.review_domain(label), label)
        rows = []
        for part in ("calibration", "validation"):
            for domain, label in labels.items():
                program = sorted(scopes[label])[0]
                for kind in ("known", "unknown"):
                    for index in range(5):
                        rows.append(dict(
                            program=program, text=f"{part} {domain} {kind} observation {index}",
                            expected=label if kind == "known" else dataset.UNKNOWN,
                            split=part, group=f"{part}-{domain}-{kind}", domain=domain,
                            review_state="reviewed", confirmed_cause=False, exit_status=1,
                        ))
        rows.append(dict(program="git", text="training observation from a separate family",
                         expected="git.repository_missing", split="train", group="train-git",
                         review_state="reviewed", confirmed_cause=False, exit_status=128))
        report = dataset.audit(rows)
        self.assertTrue(report["minimum_sample_gate_met"])
        self.assertTrue(report["coverage"]["engine_scope_gate_met"])
        self.assertFalse(report["class_support"]["has_calibratable_class"])
        self.assertEqual(report["class_support"]["max_known_accuracy_from_class_support"], 0)

    def test_shared_labels_in_distinct_families_can_have_class_support(self):
        report = dataset.class_support(support_rows())
        label = "git.repository_missing"
        self.assertEqual(report["structurally_calibratable_labels"], [label])
        self.assertEqual(report["max_known_accuracy_from_class_support"], 1)
        self.assertEqual(report["per_class"][label]["partitions"]["train"]["source_groups"], 1)
        self.assertEqual(report["per_class"][label]["partitions"]["calibration"]["source_groups"], 1)
        self.assertTrue(report["runtime_evidence_required"])
        self.assertEqual(report["requirements"]["native_challenging_negatives_per_class"], 10)

    def test_class_support_reports_each_sample_deficit(self):
        for changes, reason in (({"train": 2}, "training_observations_below_3"),
                                ({"calibration": 19}, "calibration_positives_below_20")):
            with self.subTest(changes=changes):
                report = dataset.class_support(support_rows(**changes))
                self.assertIn(reason, report["per_class"]["git.repository_missing"]["missing_requirements"])
                self.assertFalse(report["has_calibratable_class"])
        report = dataset.class_support(support_rows()[:-1])
        self.assertIn("calibration_negatives_below_60",
                      report["per_class"]["git.repository_missing"]["missing_requirements"])

    def test_accuracy_bound_counts_unsupported_known_labels_without_scoring_them(self):
        rows = support_rows()
        rows.extend(dict(expected="git.upstream_missing", split="validation", group="unseen-family")
                    for _ in range(2))
        report = dataset.class_support(rows)
        self.assertEqual(report["known_validation_observations"], 4)
        self.assertEqual(report["structurally_supported_validation_observations"], 2)
        self.assertEqual(report["max_known_accuracy_from_class_support"], .5)
        self.assertFalse(report["known_accuracy_target_structurally_possible"])
        self.assertIn("class_support_known_accuracy_below_target", report["blockers"])

    def test_empty_support_has_no_accuracy_claim(self):
        report = dataset.class_support([])
        self.assertIsNone(report["max_known_accuracy_from_class_support"])
        self.assertFalse(report["has_calibratable_class"])


class TrainingPreflightTests(unittest.TestCase):
    def dataset(self, root):
        rows = [
            controlled_row(id="train-a", split="train", group="training-repository", text="training failure alpha"),
            controlled_row(id="cal-a", split="calibration", group="calibration-upstream",
                           expected="git.upstream_missing", text="calibration failure beta"),
        ]
        path = root / "controlled.json"
        path.write_text(json.dumps(rows))
        return ["--reviewed-split", str(path), "--evidence-class", "controlled-execution",
                "--dataset-sha256", hashlib.sha256(path.read_bytes()).hexdigest(), "--epochs", "1"]

    def test_impossible_controlled_admission_fails_before_training_or_artifact_creation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            stderr = io.StringIO()
            with patch.object(training.core, "train") as trainer, contextlib.redirect_stderr(stderr), \
                 patch.object(sys, "argv", ["train_expanded.py", *self.dataset(root), "--output", str(root / "model")]):
                with self.assertRaises(SystemExit) as error:
                    training.main()
            self.assertEqual(error.exception.code, 2)
            trainer.assert_not_called()
            self.assertIn("No class has training and calibration support", stderr.getvalue())
            self.assertFalse((root / "model").exists())

    def test_diagnostic_only_records_override_without_claiming_readiness(self):
        params = [np.zeros((4096, 32), dtype="<f4"), np.zeros((32, 123), dtype="<f4"),
                  np.zeros(123, dtype="<f4"), np.zeros(32, dtype="<f4"), np.zeros(1, dtype="<f4")]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with patch.object(training.core, "train", return_value=params), contextlib.redirect_stdout(io.StringIO()), \
                 patch.object(sys, "argv", ["train_expanded.py", *self.dataset(root), "--output", str(root / "model"),
                                            "--diagnostic-only"]):
                training.main()
            report = json.loads((root / "model" / "report.json").read_text())
            self.assertTrue(report["diagnostic_only"])
            self.assertFalse(report["class_support"]["has_calibratable_class"])
            self.assertFalse(report["production_approved"])
            self.assertFalse(report["independent_validation_claimed"])

    def test_partially_supported_validation_below_accuracy_target_fails_before_training(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            label = "git.repository_missing"
            rows = []
            for part, expected, count in (("train", label, 3), ("calibration", label, 20),
                                         ("calibration", dataset.UNKNOWN, 60), ("validation", label, 1),
                                         ("validation", "git.upstream_missing", 1)):
                for index in range(count):
                    identifier = f"{part}-{expected}-{index}"
                    rows.append(controlled_row(id=identifier, split=part, expected=expected,
                                               group=f"{part}-{expected}", text=f"observed failure {identifier}"))
            split = root / "controlled.json"
            split.write_text(json.dumps(rows))
            stderr = io.StringIO()
            with patch.object(training.core, "train") as trainer, contextlib.redirect_stderr(stderr), \
                 contextlib.redirect_stdout(io.StringIO()), patch.object(sys, "argv", [
                     "train_expanded.py", "--reviewed-split", str(split), "--evidence-class", dataset.CONTROLLED,
                     "--dataset-sha256", validation.sha256(split), "--output", str(root / "model"),
                 ]):
                with self.assertRaises(SystemExit) as error:
                    training.main()
            self.assertEqual(error.exception.code, 2)
            self.assertIn("50.00%", stderr.getvalue())
            self.assertIn("95.00%", stderr.getvalue())
            trainer.assert_not_called()
            self.assertFalse((root / "model").exists())


class NativeStageAccountingTests(unittest.TestCase):
    def test_diagnostic_training_cannot_pass_validation_even_with_perfect_native_results(self):
        status, report = validation_with_flags({"diagnostic_only": True}, {"diagnostic_only": True})
        self.assertEqual(status, 2)
        self.assertTrue(report["metrics"]["accuracy_targets_met"])
        self.assertEqual(report["blockers"], ["diagnostic_only_training"])
        self.assertFalse(report["validation_gate_met"])
        self.assertEqual(report["stage_breakdown"]["known"]["accepted_correct"], 1)
        self.assertEqual(report["stage_breakdown"]["unknown"]["abstained"], 1)

    def test_validation_rejects_non_boolean_diagnostic_flags_in_either_report(self):
        for value in ("true", "false", 0, 1, None, [], {}):
            for source in ("training", "calibration"):
                with self.subTest(value=value, source=source), self.assertRaisesRegex(
                        ValueError, "diagnostic_only must be a boolean"):
                    flags = {"diagnostic_only": value}
                    validation_with_flags(flags if source == "training" else {},
                                          flags if source == "calibration" else {})

    def test_validation_rejects_disagreeing_diagnostic_flags(self):
        for train_flag, calibration_flag in ((False, True), (True, False)):
            with self.subTest(training=train_flag, calibration=calibration_flag), self.assertRaisesRegex(
                    ValueError, "diagnostic_only flags differ"):
                validation_with_flags({"diagnostic_only": train_flag}, {"diagnostic_only": calibration_flag})

    def test_legacy_missing_diagnostic_flags_mean_false(self):
        for training_flags, calibration_flags in (({}, {}), ({"diagnostic_only": False}, {}),
                                                  ({}, {"diagnostic_only": False})):
            with self.subTest(training=training_flags, calibration=calibration_flags):
                status, report = validation_with_flags(training_flags, calibration_flags)
                self.assertEqual(status, 0)
                self.assertTrue(report["validation_gate_met"])

    def test_unknown_signature_abstentions_are_separate_from_known_coverage_loss(self):
        known = dict(expected="git.repository_missing", accepted=None, raw_top_label="git.repository_missing",
                     consensus_reason="no_asserted_signature", ood_reason="consensus_withheld")
        unknown = dict(known, expected=dataset.UNKNOWN, raw_top_label=dataset.UNKNOWN)
        missing_calibration = dict(known, consensus_reason="class_calibration_unavailable",
                                   ood_reason="class_calibration_unavailable")
        accepted = dict(known, accepted="git.repository_missing", consensus_reason="agrees", ood_reason="accepted")
        report = validation.stage_breakdown([known, unknown, missing_calibration, accepted])
        self.assertEqual(report["known"]["observations"], 3)
        self.assertEqual(report["known"]["accepted_correct"], 1)
        self.assertEqual(report["known"]["abstention_reasons"],
                         {"no_asserted_signature": 1, "class_calibration_unavailable": 1})
        self.assertEqual(report["unknown"]["observations"], 1)
        self.assertEqual(report["unknown"]["abstention_reasons"], {"no_asserted_signature": 1})

    def test_challenging_negatives_remain_a_native_requirement(self):
        positives = [("known", "known", .99, .99, .99, .99, True)] * 20
        negatives = [(dataset.UNKNOWN, dataset.UNKNOWN, .99, .99, .99, .99, False)] * 60
        self.assertEqual(ood.calibrate(positives + negatives), {})
        report = ood.controlled_calibration_evidence(positives + negatives, {"known": None})["known"]
        self.assertEqual(report["eligible_challenging_negatives"], 0)
        self.assertIn("native_challenging_negatives_below_10", report["missing_requirements"])


class CalibrationFlagTests(unittest.TestCase):
    def calibrate_with_flags(self, flags):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            split = root / "reviewed.json"
            split.write_text("[]")
            (root / "report.json").write_text(json.dumps(dict(
                reviewed_split_sha256=validation.sha256(split), evidence_class=dataset.FIELD, **flags)))
            output = root / "calibration.json"
            with patch.object(ood, "load_model", return_value=(root / "model", "1" * 64, None, None, {})), \
                 contextlib.redirect_stdout(io.StringIO()), patch.object(sys, "argv", [
                     "calibrate_ood.py", "--model-dir", str(root), "--reviewed-split", str(split),
                     "--output", str(output),
                 ]):
                ood.main()
            return json.loads(output.read_text())

    def test_calibration_rejects_non_boolean_training_flag(self):
        for value in ("true", "false", 0, 1, None, [], {}):
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "diagnostic_only must be a boolean"):
                self.calibrate_with_flags({"diagnostic_only": value})

    def test_calibration_preserves_boolean_flag_and_legacy_default(self):
        for flags, expected in (({}, False), ({"diagnostic_only": False}, False), ({"diagnostic_only": True}, True)):
            with self.subTest(flags=flags):
                report = self.calibrate_with_flags(flags)
                self.assertIs(report["diagnostic_only"], expected)


if __name__ == "__main__":
    unittest.main()
