import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

if __package__:
    from .factorial_report import ARMS, report
    from .run import digest, read, save
else:
    from factorial_report import ARMS, report
    from run import digest, read, save


class FactorialReportTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        manifest = {
            "spec": {"arms": {a: {} for a in ARMS}},
            "cases": [{"id": f"q{i}", "family": f"family-{i // 2}", "domain": "test"} for i in range(4)],
        }
        save(self.root / "manifest.json", manifest)
        for arm in ARMS:
            p, w, d, e = map(int, arm[1::2])
            for i, case in enumerate(manifest["cases"]):
                # Context depends solely on E. Answer has either synergy or antagonism.
                ans = p and w if i < 2 else d != e
                grade = {"context_pass": bool(e), "answer_pass": bool(ans)}
                save(self.root / arm / f"q{i}.json", {
                    **case, "arm": arm, "error": None, "grade": grade,
                    "manifest_id": digest(manifest), "case_digest": digest(case),
                })

    def test_all_contrasts(self):
        result = report(self.root)
        self.assertTrue(result["complete"])
        self.assertEqual(64, result["valid_runs"])
        overall = result["overall"]
        self.assertEqual(16, len(overall["arms"]))
        self.assertEqual(120, len(overall["pairs"]))
        self.assertEqual(4, len(overall["effects"]))
        self.assertEqual(6, len(overall["interactions"]))
        self.assertEqual(1, overall["effects"]["e"]["context"]["delta"])
        self.assertEqual(0, overall["effects"]["d"]["answer"]["delta"])
        self.assertEqual(.25, overall["effects"]["p"]["answer"]["delta"])
        self.assertEqual(0, overall["standalone"]["p"]["answer"]["delta"])
        self.assertEqual(.5, overall["standalone"]["d"]["answer"]["delta"])
        self.assertEqual(.5, overall["interactions"]["pw"]["answer"]["delta"])
        self.assertEqual(-1, overall["interactions"]["de"]["answer"]["delta"])
        self.assertEqual(0, overall["interactions"]["pd"]["answer"]["delta"])
        self.assertEqual([-2, -2], result["families"]["family-1"]["interactions"]["de"]["answer"]["ci95"])
        contrast = overall["pairs"]["p0w0d0e1->p1w1d0e0"]["answer"]
        self.assertEqual(["q0", "q1"], contrast["win_ids"])
        self.assertEqual(["q2", "q3"], contrast["loss_ids"])
        self.assertEqual(0, contrast["delta"])
        self.assertLess(contrast["ci95"][0], 0)
        self.assertGreater(contrast["ci95"][1], 0)

    def test_no_partial_estimates(self):
        arm = self.root / ARMS[0]
        (arm / "q0.json").unlink()
        for index, patch in [(1, {"error": "timeout"}), (2, {"grade": {"context_pass": 1, "answer_pass": False}}),
                             (3, {"case_digest": "stale"})]:
            path = arm / f"q{index}.json"
            save(path, {**read(path), **patch})
        result = report(self.root)
        self.assertFalse(result["complete"])
        self.assertIsNone(result["overall"])
        self.assertEqual(60, result["valid_runs"])
        self.assertEqual(2, len(result["issues"]["invalid"]))
        self.assertEqual(1, len(result["issues"]["missing"]))
        self.assertEqual(1, len(result["issues"]["errors"]))

    def test_cli_and_bad_manifest(self):
        out = self.root / "analysis.json"
        cmd = [sys.executable, "-B", str(Path(__file__).with_name("factorial_report.py")), str(self.root)]
        subprocess.run(cmd + ["--output", str(out)], check=True)
        self.assertEqual(json.loads(out.read_text(encoding="utf-8")), report(self.root))
        path = self.root / "manifest.json"
        data = read(path)
        data["spec"]["arms"].pop(ARMS[0])
        save(path, data)
        with self.assertRaises(ValueError):
            report(self.root)


if __name__ == "__main__":
    unittest.main()
