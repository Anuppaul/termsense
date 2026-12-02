"""Development-only A/B acceptance tests."""
import math
import unittest
from compare_hotpath import evaluate


class HotpathComparisonTests(unittest.TestCase):
    def item(self, before, after, name="capture"):
        return {"scenarios": [{"name": name, "baseline_p95_ms": before,
                               "candidate_p95_ms": after}]}

    def test_repeatable_improvement_passes(self):
        report = evaluate(self.item([2.0, 2.1], [1.6, 1.7]))
        self.assertTrue(report["candidate_performance_accepted"])
        self.assertFalse(report["release_gate_evaluated"])

    def test_aggregate_gain_cannot_hide_regressing_repeat(self):
        report = evaluate(self.item([2.0, 2.0], [1.3, 2.3]))
        self.assertFalse(report["candidate_performance_accepted"])

    def test_unified_cli_result_fails(self):
        report = evaluate(self.item([5.213, 5.531], [5.990, 5.534]))
        self.assertFalse(report["candidate_performance_accepted"])

    def test_all_scenarios_must_pass(self):
        report = evaluate({"scenarios": self.item([2, 2], [1.7, 1.7])["scenarios"] +
                           self.item([3, 3], [3.1, 3.2], "inference")["scenarios"]})
        self.assertFalse(report["candidate_performance_accepted"])

    def test_invalid_or_misleading_inputs_rejected(self):
        cases = [self.item([1], [0.8]), self.item([1, 2], [0.8]),
                 self.item([1, math.nan], [0.8, 0.7]),
                 self.item([1, 2], [0.8, 0]),
                 {"scenarios": self.item([2, 2], [1, 1])["scenarios"] * 2}]
        for data in cases:
            with self.subTest(data=data), self.assertRaises(ValueError):
                evaluate(data)


if __name__ == "__main__":
    unittest.main()
