import hashlib
from pathlib import Path
import tempfile
import unittest

if __package__:
    from .run import HERE, add_graph, cases, digest, read, request, save, validate_spec
    from .report import report
else:
    from run import HERE, add_graph, cases, digest, read, request, save, validate_spec
    from report import report


class Experiment(unittest.TestCase):
    def setUp(self):
        self.spec = read(HERE / "pilot.json")

    def test_engine_never_receives_labels(self):
        value = request(cases()[0], self.spec, "guided")
        self.assertEqual(set(value), {"query", "documents", "config", "definition"})
        self.assertEqual(value["definition"], self.spec["arms"]["guided"])

    def test_admin_export_as_arm(self):
        exported = "operands=" + str(HERE / "operands.json")
        add_graph(self.spec, exported)
        validate_spec(self.spec)
        self.assertEqual(self.spec["arms"]["operands"], read(HERE / "operands.json"))
        with self.assertRaises(ValueError):
            add_graph(self.spec, exported)
        self.spec["arms"]["Guided"] = self.spec["arms"]["guided"]
        with self.assertRaises(ValueError):
            validate_spec(self.spec)

    def test_reject_external_endpoint_and_embedded_credentials(self):
        chat = self.spec["config"]["ai"]["chat"]
        for address in ("http://example.org/v1", "http://user@localhost/v1", "http://localhost/v1?key=hidden"):
            chat["baseUrl"] = address
            with self.assertRaises(ValueError):
                validate_spec(self.spec)
        chat.update(baseUrl="http://127.0.0.1:18180/v1", apiKey="dummy")
        with self.assertRaises(ValueError):
            validate_spec(self.spec)

    def test_reject_mixed_records_even_if_both_grades_pass(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            corpus = [c for c in cases() if c["family"] == "simple"]
            save(root / "manifest.json", {
                "spec": self.spec, "cases": corpus, "family": "simple",
                "grader_sha256": hashlib.sha256((HERE / "cases.py").read_bytes()).hexdigest(),
            })
            case = corpus[0]
            for arm in self.spec["arms"]:
                save(root / arm / (case["id"] + ".json"), {
                    "id": case["id"], "family": case["family"], "domain": case["domain"],
                    "arm": arm, "case_digest": digest(case), "manifest_id": "another run",
                    "error": None, "elapsed_ms": 1,
                    "grade": {"context_pass": True, "answer_pass": True},
                })
            result = report(root)
            self.assertFalse(result["complete"])
            self.assertEqual(result["overall"]["paired"], 0)
            self.assertEqual(result["overall"]["planned"], 20)
            self.assertIn(case["id"], result["issues"]["baseline"]["invalid"])
