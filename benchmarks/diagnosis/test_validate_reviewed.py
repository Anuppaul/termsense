"""Regression checks for the reviewed native validation gate."""
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np

import calibrate_ood as ood
import independent_dataset as dataset
import validate_reviewed as validation
from test_dataset_pipeline import controlled_row


class NativeValidationTests(unittest.TestCase):
    def test_controlled_run_reports_actual_abstention_even_with_no_gates(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            label = "git.repository_missing"
            split = root / "controlled.json"
            split.write_text(json.dumps([
                controlled_row(),
                controlled_row(id="unknown-002", text="unknown option requires a value",
                               group="unknown-option", expected=dataset.UNKNOWN),
            ]))
            dataset_pin = validation.sha256(split)
            binary = root / "native"
            binary.write_bytes(b"fixture binary")
            model_digest = "1" * 64
            (root / "report.json").write_text(json.dumps({
                "reviewed_split_sha256": dataset_pin, "evidence_class": "controlled-execution"}))
            calibration = root / "calibration.json"
            calibration.write_text(json.dumps({
                "dataset_sha256": dataset_pin, "model_sha256": model_digest,
                "calibration_binary_sha256": validation.sha256(binary), "model_mode": "embedded",
                "evidence_class": "controlled-execution", "gates": {}, "production_approved": False,
            }))
            output = root / "validation.json"
            with patch.object(validation, "load_model", return_value=(root, model_digest, None, None, {label: {"git"}})), \
                 patch.object(validation, "candidate", return_value=(None, label, "agrees", "class_calibration_unavailable")) as native:
                result = validation.main([
                    "--reviewed-split", str(split), "--dataset-sha256", dataset_pin,
                    "--evidence-class", "controlled-execution", "--embedded", "--binary", str(binary),
                    "--model-dir", str(root), "--calibration", str(calibration), "--output", str(output),
                ])
                self.assertEqual(native.call_count, 2)
                self.assertTrue(all(call.kwargs["embedded"] for call in native.call_args_list))
            report = json.loads(output.read_text())
            self.assertEqual(result, 2)
            self.assertEqual(report["metrics"]["known_accuracy"], 0)
            self.assertEqual(report["metrics"]["unknown_false_acceptance"], 0)
            self.assertEqual(report["metrics"]["abstention_rate"], 1)
            self.assertFalse(report["validation_gate_met"])
            self.assertIn("no_calibrated_classes", report["blockers"])

    def test_calibration_observes_native_consensus_and_matches_cosine(self):
        label = "git.repository_missing"
        labels = [validation.UNKNOWN] + sorted(dataset.scopes())
        index = labels.index(label)
        embeddings = np.zeros((4096, 32), dtype="<f4")
        embeddings[:, :2] = [1., 2.]
        classes = np.zeros((32, 123), dtype="<f4")
        bias = np.zeros(123, dtype="<f4")
        bias[index] = 12.
        params = [embeddings, classes, bias, np.zeros(32, dtype="<f4"), np.array([12.], dtype="<f4")]
        artifact = b"TSNV2F32" + b"".join(array.tobytes() for array in params)
        digest = hashlib.sha256(artifact).hexdigest()
        center = ood.unit(np.arange(1., 33.))
        binary = validation.ROOT / "target/release/termsense"
        known = dict(program="git", text="fatal: not a git repository", expected=label,
                     exit_status=128, split="calibration")
        negated = dict(known, text="fatal: not a git repository was not observed",
                       expected=validation.UNKNOWN)

        with tempfile.TemporaryDirectory() as directory:
            model = Path(directory) / "fixture.tsmodel"
            model.write_bytes(artifact)
            admitted, withheld = ood.observations(params, {label: center}, [known, negated], binary, model, digest)
            self.assertTrue(admitted[6])
            self.assertFalse(withheld[6])
            self.assertEqual(admitted[1], label)

            calibration = Path(directory) / "fixture-calibration.json"
            for floor, expected in [(admitted[5] - .01, True), (admitted[5] + .01, False)]:
                report = json.dumps({
                    "schema_version": 1, "model_sha256": digest, "dataset_sha256": "a" * 64,
                    "production_approved": False, "gates": {label: [.6, .15, .7, floor]},
                    "centroids": {label: center.tolist()},
                }).encode()
                calibration.write_bytes(report)
                result = subprocess.run([
                    str(binary), "neural-expanded", "git", "--status", "128", "--model", str(model),
                    "--sha256", digest, "--calibration", str(calibration), "--calibration-sha256",
                    hashlib.sha256(report).hexdigest(),
                ], input=known["text"], text=True, capture_output=True, check=True, timeout=10)
                native = json.loads(result.stdout)["ood"]
                self.assertAlmostEqual(native["similarity"], admitted[5], places=6)
                self.assertEqual(native["accepted"], expected)

    def test_training_and_calibration_leave_held_out_scoring_to_native_validation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            split = root / "reviewed.json"
            held_out = {
                "id": "fixture", "program": "git", "text": "fatal: not a git repository",
                "expected": "git.repository_missing", "exit_status": 128,
                "split": "validation", "group": "fixture",
                "provenance": "controlled_local_execution", "review_state": "reviewed",
                "confirmed_cause": False,
            }
            calibration_case = dict(held_out, id="calibration-fixture", program="apt-get",
                                    text="E: Unable to locate package sample", exit_status=100,
                                    expected="apt.package_unavailable", split="calibration",
                                    group="calibration-fixture")
            split.write_text(json.dumps([held_out, calibration_case]))
            model = root / "model"
            runner = Path(__file__).resolve().parent
            subprocess.run([
                sys.executable, str(runner / "train_expanded.py"), "--epochs", "1",
                "--reviewed-split", str(split), "--output", str(model),
            ], capture_output=True, check=True)
            training = json.loads((model / "report.json").read_text())
            self.assertIsNone(training["validation"])
            output = root / "calibration.json"
            subprocess.run([
                sys.executable, str(runner / "calibrate_ood.py"), "--reviewed-split", str(split),
                "--model-dir", str(model), "--output", str(output),
            ], capture_output=True, check=True)
            calibration = json.loads(output.read_text())
            self.assertIsNone(calibration["validation"])
            self.assertEqual(calibration["calibration"]["counts"]["known"], 1)
            self.assertEqual(calibration["calibration_binary_sha256"], validation.sha256(
                validation.ROOT / "target/release/termsense"
            ))

    def test_abstentions_count_against_accuracy_and_unknown_accepts_count_as_errors(self):
        metrics = validation.measure([
            ("git.repository_missing", "git.repository_missing"),
            ("git.authentication_failure", None),
            ("git.repository_missing", "git.authentication_failure"),
            ("__unknown__", None),
            ("__unknown__", "git.repository_missing"),
        ])
        self.assertEqual(metrics["known_accuracy"], 1 / 3)
        self.assertEqual(metrics["unknown_false_acceptance"], 1 / 2)
        self.assertEqual(metrics["counts"]["known_abstained"], 1)
        self.assertEqual(metrics["counts"]["known_wrong"], 1)
        self.assertEqual(metrics["known_incorrect_classification_rate"], 1 / 3)
        self.assertEqual(metrics["incorrect_classification_rate"], 2 / 5)
        self.assertEqual(metrics["known_abstention_rate"], 1 / 3)
        self.assertEqual(metrics["abstention_rate"], 2 / 5)
        self.assertFalse(metrics["accuracy_targets_met"])

    def test_domain_rates_use_the_reviewed_domain_of_unknown_inputs(self):
        metrics = validation.measure_scoped([
            ("git", "git.repository_missing", "git.repository_missing"),
            ("networking", validation.UNKNOWN, "git.repository_missing"),
            ("networking", validation.UNKNOWN, None),
            (None, validation.UNKNOWN, None),
        ])
        self.assertEqual(metrics["known_accuracy"], 1)
        self.assertEqual(metrics["per_domain"]["networking"]["unknown_false_acceptance"], .5)
        self.assertEqual(metrics["per_domain"]["git"]["known_accuracy"], 1)
        self.assertIsNone(metrics["per_domain"]["git"]["unknown_false_acceptance"])
        self.assertEqual(metrics["per_domain"]["unassigned"]["counts"]["unknown"], 1)

    def test_source_concentration_does_not_satisfy_engine_coverage(self):
        rows = [dict(split="validation", expected="network.connection_timeout", group="same-incident"),
                dict(split="validation", expected=dataset.UNKNOWN, domain="networking", group="same-incident")]
        coverage = dataset.domain_coverage(rows)
        self.assertFalse(coverage["engine_scope_gate_met"])
        self.assertEqual(coverage["per_domain"]["networking"]["validation"]["source_groups"], 1)
        self.assertEqual(coverage["per_domain"]["networking"]["collection_shortfall"], 98)
        for i, row in enumerate(rows):
            row.update(group=f"same-incident-alias-{i}", source_evidence={"url": "https://github.com/curl/curl/issues/1"})
        rows.append(dict(rows[0], source_evidence={"url": "https://github.com/curl/curl/issues/2"}))
        coverage = dataset.domain_coverage(rows)
        self.assertIn("networking", coverage["insufficient_validation_domains"])
        self.assertEqual(coverage["per_domain"]["networking"]["validation"]["source_incidents"], 1)

    def test_each_domain_requires_labeled_validation_and_distinct_incidents(self):
        labels = {}
        for label in dataset.scopes():
            labels.setdefault(dataset.review_domain(label), label)
        self.assertCountEqual(labels, dataset.REVIEW_DOMAINS)
        rows = []
        for domain, label in labels.items():
            rows.append(dict(split="validation", expected=label, group=f"{domain}-known"))
            rows.append(dict(split="validation", expected=dataset.UNKNOWN, domain=domain,
                             group=f"{domain}-unknown"))
        self.assertTrue(dataset.domain_coverage(rows)["engine_scope_gate_met"])
        last_domain = rows[-1].pop("domain")
        coverage = dataset.domain_coverage(rows)
        self.assertFalse(coverage["engine_scope_gate_met"])
        self.assertEqual(coverage["insufficient_validation_domains"], [last_domain])
        self.assertEqual(coverage["per_domain"]["unassigned"]["validation"]["unknown"], 1)

    def test_export_preserves_reviewed_unknown_domain(self):
        item, = dataset.prepare([dict(program="git", text="unfamiliar failure", exit_status=1,
                                      source_group="fixture", proposed_label=None)])
        item.update(decision="approve", reviewed_label=dataset.UNKNOWN, reviewed_domain="git",
                    partition="validation")
        self.assertEqual(dataset.split([item])[0]["domain"], "git")
        item["reviewed_domain"] = "made_up_domain"
        with self.assertRaisesRegex(ValueError, "Invalid reviewed domain"):
            dataset.split([item])

    def test_empty_reviewed_split_records_the_blockers_before_opening_an_artifact(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            split = root / "reviewed.json"
            output = root / "report.json"
            split.write_text("[]")
            status = validation.main([
                "--reviewed-split", str(split),
                "--model-dir", str(root / "missing-model"),
                "--calibration", str(root / "missing-calibration"),
                "--output", str(output),
            ])
            self.assertEqual(status, 2)
            report = json.loads(output.read_text())
            self.assertEqual(report["status"], "blocked")
            self.assertIsNone(report["metrics"])
            self.assertIn("validation_unknown_below_60", report["blockers"])
            self.assertIn("validation_domain_scope_incomplete", report["blockers"])
            self.assertCountEqual(report["coverage"]["insufficient_validation_domains"], dataset.REVIEW_DOMAINS)


if __name__ == "__main__":
    unittest.main()
