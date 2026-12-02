"""Regression checks for the reviewed native validation gate."""
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np

import calibrate_ood as ood
import independent_dataset as dataset
import validate_reviewed as validation


class NativeValidationTests(unittest.TestCase):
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
        self.assertFalse(metrics["accuracy_targets_met"])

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


if __name__ == "__main__":
    unittest.main()
