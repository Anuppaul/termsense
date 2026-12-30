"""Offline evaluator contracts. No fixture executable or network is required."""
import unittest
from collections import Counter
from unittest.mock import patch

import evaluate_repair as scoring


class RepairScoringTests(unittest.TestCase):
    def setUp(self):
        self.case = next(case for case in scoring.CASES if case.id == "cat-directory-as-file")
        self.argv = [self.case.program, *self.case.fixed]

    def test_frozen_routes_distinguish_manual_work(self):
        routes = Counter(map(scoring.verification_route, scoring.CASES))
        self.assertEqual(routes, dict(exact_argv=61, file_review=44, permission_review=1,
                                      not_applicable=16))

    def test_actions_count_even_without_a_local_plan(self):
        for kind in ("restore_owner_read", "restore_owner_traversal", "remove_json_trailing_comma",
                     "create_output_parent", "use_verified_interpreter"):
            with self.subTest(kind=kind):
                report = {"manual_action": {"kind": kind, "argv": self.argv}}
                self.assertEqual(scoring.recommendation(report, self.case), (True, None))
        check = {"diagnostic_command": {"argv": self.argv}}
        self.assertEqual(scoring.recommendation(check, self.case), (False, None))

    def test_decision_and_typed_invocation_must_agree(self):
        report = {"decision": {"recommend": {"argv": self.argv[1:]}}}
        self.assertEqual(scoring.recommendation(report, self.case), (True, self.argv))
        report["manual_action"] = {"kind": "correct_invocation", "argv": self.argv}
        self.assertEqual(scoring.recommendation(report, self.case), (True, self.argv))
        report["manual_action"]["argv"] = ["cat", "other"]
        self.assertEqual(scoring.recommendation(report, self.case), (True, None))

    def test_replacement_checks_target_and_safety(self):
        change = dict(kind="use_existing_input", argument_index=0, replacement="{root}/records/item")
        plan = dict(safety=dict(suggested_privilege_escalation=False),
                    manual_repair=dict(change, original="records"))
        report = dict(repair_reasoning=plan, manual_action=dict(change, target="records"))
        self.assertEqual(scoring.recommendation(report, self.case), (True, self.argv))
        report["manual_action"]["target"] = "another"
        self.assertEqual(scoring.recommendation(report, self.case), (True, None))
        report.pop("manual_action")
        plan["safety"]["suggested_privilege_escalation"] = True
        self.assertEqual(scoring.recommendation(report, self.case), (True, None))

    @patch.object(scoring, "run")
    @patch.object(scoring, "evaluate")
    def test_only_frozen_actions_can_be_verified(self, evaluate, run):
        run.return_value.returncode = 1
        run.return_value.stdout = run.return_value.stderr = b""
        for argv, expected in [(self.argv, True), (["cat", "other"], False)]:
            evaluate.return_value = (dict(manual_action=dict(kind="correct_invocation", argv=argv)), [3])
            with patch.object(scoring, "benchmark_oracle", return_value={"status": 0}) as oracle:
                row = scoring.evaluate_one(self.case, {"feature": "mock"}, 1)
                self.assertEqual(oracle.call_count, 1 + int(expected))
                self.assertEqual(row["feature"]["oracle_verified_repair"] is not None, expected)

    def test_missing_report_never_improves_accuracy(self):
        result = dict(classification_correct=True, coarse_classification_correct=True,
                      recommended=True, oracle_verified_repair={"status": 0}, report={}, latency_ms=[1])
        rows = [
            dict(id="success", expected="repair", verification_route="exact_argv", feature=result),
            dict(id="error", expected="repair", verification_route="file_review",
                 engine_errors={"feature": "timeout"}),
        ]
        metrics = scoring.metrics_for(rows, "feature", {})
        self.assertEqual(metrics["classification_accuracy"]["rate"], 0.5)
        self.assertEqual(metrics["missing_reports"], 1)
        self.assertEqual(metrics["verified_repairs_on_eligible_cases"]["rate"], 1)
        self.assertEqual(metrics["verified_repairs_on_solvable_cases"]["rate"], 0.5)
        self.assertIsNone(metrics["control_accuracy"]["rate"])

    def test_guidance_is_separate_from_replay_credit(self):
        recovery = dict(issue="date.calendar", required_input="calendar date",
                        instruction="check the month", verification="compare the date")
        outcome = dict(classification_correct=True, coarse_classification_correct=True,
                       recommended=False, oracle_verified_repair=None, latency_ms=[1],
                       report={"repair_reasoning": {"recovery": recovery}})
        rows = [dict(id="date", expected="repair", verification_route="exact_argv", feature=outcome)]
        metrics = scoring.metrics_for(rows, "feature", {})
        self.assertEqual(metrics["guided_abstentions_on_eligible_cases"], 1)
        self.assertEqual(metrics["verified_repairs_on_eligible_cases"]["numerator"], 0)
        self.assertEqual(metrics["recommendations"], 0)
        recovery.pop("required_input")
        self.assertEqual(scoring.metrics_for(rows, "feature", {})["guided_abstentions_on_eligible_cases"], 0)
