"""Regression checks for the reviewed native validation gate."""
import json
import tempfile
import unittest
from pathlib import Path

import validate_reviewed as validation


class NativeValidationTests(unittest.TestCase):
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
