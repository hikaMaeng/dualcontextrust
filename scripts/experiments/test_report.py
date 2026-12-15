import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

if __package__:
    from .cases import cases
    from .report import _case_digest, report
else:
    from cases import cases
    from report import _case_digest, report


class PilotReport(unittest.TestCase):
    def setUp(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.root = Path(root.name)
        self.rows = cases()
        for arm in ("citations", "guided"):
            (self.root / arm).mkdir()
            for i, row in enumerate(self.rows):
                grade = {
                    "context_pass": arm == "guided",
                    "answer_pass": (arm == "guided" and i < 30) or (arm == "citations" and 25 <= i < 35),
                }
                self.write(i, arm, grade=grade, error=None)

    def path(self, i, arm="guided"):
        return self.root / arm / (self.rows[i]["id"] + ".json")

    def write(self, i, arm="guided", **edits):
        row = self.rows[i]
        record = {k: row[k] for k in ("id", "family", "domain")}
        record.update(arm=arm, case_digest=_case_digest(row), elapsed_ms=i + 1,
                      error=None, grade={"context_pass": True, "answer_pass": True})
        record.update(edits)
        self.path(i, arm).write_text(json.dumps(record), encoding="utf-8")

    def test_clustered_transitions(self):
        result = report(self.root, check_current=True)
        self.assertTrue(result["complete"])
        summary = result["overall"]
        self.assertEqual(120, summary["paired"])
        self.assertEqual(120, summary["planned"])
        self.assertEqual(114, summary["elapsed"]["baseline"]["p95_ms"])
        self.assertEqual([1, 1], summary["context"]["delta_ci95"])
        self.assertEqual(20, summary["context"]["clusters"])
        self.assertEqual(20, result["families"]["sequential"]["paired"])
        answers = summary["answer"]
        self.assertEqual(25, answers["wrong_to_right"])
        self.assertEqual(5, answers["right_to_wrong"])
        self.assertEqual(5, answers["both_right"])
        self.assertEqual(85, answers["both_wrong"])
        self.assertEqual(20 / 120, answers["delta"])
        self.assertLess(answers["delta_ci95"][0], answers["delta_ci95"][1])
        self.assertEqual(answers, report(self.root)["overall"]["answer"])

    def test_errors_and_digests(self):
        self.path(0).unlink()
        self.path(1).write_text("{", encoding="utf-8")
        self.write(2, error="timeout")
        self.write(3, case_digest="a" * 64)
        self.write(4, grade={"context_pass": 1, "answer_pass": True})
        self.write(5, elapsed_ms=float("inf"))
        self.write(6, case_digest="b" * 64)
        self.write(6, "citations", case_digest="b" * 64)
        self.write(7, family="mismatched")
        result = report(self.root)
        self.assertFalse(result["complete"])
        issues = result["issues"]["candidate"]
        self.assertEqual(4, len(issues["invalid"]))
        self.assertEqual([self.rows[2]["id"]], issues["errors"])
        self.assertEqual([self.rows[0]["id"]], issues["missing"])
        self.assertEqual([self.rows[3]["id"]], result["issues"]["digest_mismatch"])
        summary = result["overall"]
        self.assertEqual(113, summary["paired"])
        self.assertEqual(7, summary["unpaired"])
        self.assertIsNone(summary["context"]["delta_ci95"])
        self.assertEqual(113 / 120, summary["context"]["candidate_rate"])
        self.assertEqual(114 / 120, summary["context"]["unpaired_inclusive"]["candidate_rate"])
        self.assertEqual(112, report(self.root, check_current=True)["overall"]["paired"])

    def test_bad_arms(self):
        with self.assertRaises(ValueError):
            report(self.root, baseline="../citations")
        with self.assertRaises(ValueError):
            report(self.root, candidate="citations")


if __name__ == "__main__":
    unittest.main()
