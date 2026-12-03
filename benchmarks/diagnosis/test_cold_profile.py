import io
import unittest
from summarize_cold_profile import FIELDS, RESOURCE_FIELDS, STAGES, summarize

class ProfileTests(unittest.TestCase):
    def profile(self, stages):
        header="\t".join(("stage",*FIELDS))+"\n"
        return io.StringIO(header+"".join(
            stage+"\t6000\t2000\t1000\t3000000\t1000000\t3\t100\t200\n"
            for stage in stages))

    def test_mixed_cpu_attribution(self):
        report=summarize(self.profile(STAGES*2))
        self.assertEqual(report["cycles"],2)
        self.assertEqual(report["measured_cpu_per_cycle_ms"],13.2)
        self.assertEqual(report["stages"]["inference"]["wall_p95_ms"],6)
        self.assertEqual(report["stages"]["inference"]["launcher_cpu_p95_ms"],.3)
        self.assertFalse(report["release_gate_evaluated"])

    def test_isolated(self):
        self.assertEqual(summarize(self.profile(["inference"]*2))["workload"],"isolated")

    def test_resource_counters(self):
        header = "\t".join(("stage", *FIELDS, *RESOURCE_FIELDS))
        row = "inference\t6000\t2000\t1000\t3000000\t1000000\t3\t100\t200\t45\t0\t2\t3\t4096"
        report = summarize(io.StringIO(header + "\n" + row + "\n"))
        counters = report["stages"]["inference"]["resources"]
        self.assertEqual(counters["minor_faults"], {"p95": 45, "max": 45})
        self.assertEqual(counters["max_rss_kib"]["p95"], 4096)
        self.assertFalse(report["release_gate_evaluated"])

    def test_truncated_resource_row_rejected(self):
        header = "\t".join(("stage", *FIELDS, *RESOURCE_FIELDS))
        with self.assertRaisesRegex(ValueError, "Malformed"):
            summarize(io.StringIO(header + "\ninference\t1\n"))

    def test_partial_cycle_is_rejected(self):
        with self.assertRaisesRegex(ValueError,"Incomplete"):
            summarize(self.profile(STAGES[:-1]))

if __name__=="__main__":
    unittest.main()
