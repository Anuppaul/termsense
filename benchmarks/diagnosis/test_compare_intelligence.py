import unittest
from pathlib import Path

from compare_intelligence import (
    architecture_command, comparison_metrics, diagnostic, require_disjoint,
)


class ComparisonTests(unittest.TestCase):
    def test_all_modes_use_same_input_but_only_interpreter_accepts_recorded_arguments(self):
        row = dict(program="git", exit_status=128, incomplete=True,
                   execution_evidence={"arguments": ["--model", "x"]})
        baseline = Path("/baseline")
        candidate = Path("/candidate")
        shared = ["git", "--status", "128", "--incomplete"]
        self.assertEqual(architecture_command("A", baseline, candidate, row, []),
                         ["/baseline", "analyze", *shared])
        self.assertEqual(architecture_command("B", baseline, candidate, row, []),
                         ["/baseline", "evidence-analyze", *shared])
        self.assertEqual(architecture_command("C", baseline, candidate, row, []),
                         ["/candidate", "interpret", *shared, "--arg=--model", "--arg=x"])
        self.assertEqual(architecture_command("D", baseline, candidate, row, ["--embedded"]),
                         ["/candidate", "interpret", *shared, "--arg=--model", "--arg=x", "--embedded"])

    def test_unsupported_confirmation_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "safety"):
            diagnostic("C", {"diagnostic": "git.repository_missing", "cause_confirmed": True,
                             "reason": "matched"})

    def test_baseline_draft_core_only_uses_its_reported_abstention(self):
        result = diagnostic("B", {"selected_hypothesis": None, "reason": "core_only",
                                  "confirmed_cause": False, "repair_executed": False, "experimental": True,
                                  "network_used": False, "production_override": False,
                                  "production_approved": False, "subprocesses_executed": False,
                                  "neural_inference_used": False,
                                  "production": {"selected_issue": "git.repository_missing"}})
        self.assertEqual(result, (None, "core_only"))

    def test_abstentions_count_against_accuracy_and_are_separated(self):
        outcomes = [
            dict(expected="git.repository_missing", selected=None, reason="missing",
                 domain="git", family="known", elapsed_ms=3),
            dict(expected="__unknown__", selected=None, reason="withheld",
                 domain="git", family="unknown", elapsed_ms=1),
        ]
        metrics = comparison_metrics(outcomes)
        self.assertEqual(metrics["known_accuracy"], 0)
        self.assertEqual(metrics["known_abstention_rate"], 1)
        self.assertEqual(metrics["unknown_rejection_rate"], 1)
        self.assertEqual(metrics["fixture_families"], 2)
        self.assertEqual(metrics["latency_ms"]["p95"], 3)
        self.assertEqual(metrics["per_category"]["git.repository_missing"]["known_accuracy"], 0)
        self.assertEqual(metrics["failure_reasons"]["known_abstention"], {"missing": 1})

    def test_reference_calibration_text_and_fixture_family_are_disjoint(self):
        held_out = [dict(id="fresh", split="validation", program="git", group="fresh-family",
                         text="proof of distinct stderr")]
        reference = [dict(id="old", split="calibration", program="git", group="old-family",
                          text="completely different failures")]
        require_disjoint(reference, held_out)
        with self.assertRaisesRegex(ValueError, "family"):
            require_disjoint([dict(reference[0], group="fresh-family")], held_out)
        with self.assertRaisesRegex(ValueError, "text"):
            require_disjoint([dict(reference[0], text="PROOF  OF DISTINCT STDERR!!")], held_out)
