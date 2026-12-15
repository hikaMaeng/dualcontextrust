import hashlib
from pathlib import Path
import tempfile
import unittest

if __package__:
    from .cases import cases, grade
    from .factorial import factorial_spec
    from .factorial_audit import audit
    from .run import HERE, digest, read, save
else:
    from cases import cases, grade
    from factorial import factorial_spec
    from factorial_audit import audit
    from run import HERE, digest, read, save


def fixture(case, arm, graph, identifier, model):
    policy = graph["request"]["nodes"]["strategy"]["body"]
    p, w, d, e = map(int, arm[1::2])
    doc = case["documents"][0]
    text = doc["text"]
    length = len(text.encode())
    citation = dict(document_id=doc["id"], revision=doc["revision"], text=text, start_byte=0, end_byte=length)
    span = dict(source=doc["id"], revision=doc["revision"], sourceStartByte=0, sourceEndByte=length,
                startByte=0, endByte=length)
    suffix = ("\n프로시저: 조건 검토" if p else "") + ("\n해석" if w else "")
    body = text + suffix
    answer = case["gold"]["expected"][0]
    prompt = policy["answerPrompt"].replace("{{query}}", case["query"]).replace("{{context}}", body)
    events, activity = [], []

    def call(stage, phase):
        event = dict(stage=stage, model=model, prompt="system\n\n" + prompt, ok=True,
                     server="http://127.0.0.1:18180/v1", response=answer, truncated=False,
                     tokens=dict(input=4, output=5, reasoning=1, source="server"))
        activity.append({"phase": phase, "value": {"calls": [event]}})

    if p:
        events.append({"node": "procedure-select"})
    if p or w:
        events.append({"node": "context-writer"})
    if w:
        call("writer", "cite-item:writer:0")
    if d:
        call("cited-plan", "cite-plan")
    call("answer", "cite-item:draft:0")
    plan = {
        "path": {**policy, "revision": "test/project-graph/" + arm, "writerId": 1 if w else None},
        "stop": "passed",
        "items": [{"id": "q1"}],
        "presentation": {"status": "included" if suffix else "citations",
                         "evidenceBytes": length, "addedBytes": len(suffix.encode())},
        "evidence": {"spans": [span], "contentDigest": hashlib.sha256(body.encode()).hexdigest()},
    }
    if e:
        call("evaluate", "cite-item:evaluate:0")
        plan["rounds"] = [{"addedItemIds": ["q-r1-1"]}, {"addedItemIds": []}]
        plan["items"].append({"id": "q-r1-1"})
        plan["evaluation"] = {"stop": "passed"}
        call("answer", "cite-item:draft:1")
        call("evaluate", "cite-item:evaluate:1")
    result = {"answers": {"after": {"text": answer}}, "context": body, "citations": [citation],
              "pairs": [{"procedureId": 1 if p else None}], "plan": plan, "coverage": "ok"}
    run = {"result": result, "revision": arm, "activity": activity, "events": events}
    return dict(id=case["id"], family=case["family"], domain=case["domain"], arm=arm, error=None,
                manifest_id=identifier, case_digest=digest(case), calls=len(activity), run=run,
                grade=grade(case, body, answer, "ok"))


class AuditTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.case = cases()[0]
        spec = factorial_spec(read(HERE / "pilot.json"))
        model = spec["config"]["ai"]["chat"]["model"]
        manifest = {"spec": spec, "cases": [self.case],
                    "grader_sha256": hashlib.sha256((HERE / "cases.py").read_bytes()).hexdigest()}
        save(self.root / "manifest.json", manifest)
        for arm, graph in spec["arms"].items():
            record = fixture(self.case, arm, graph, digest(manifest), model)
            save(self.root / arm / (self.case["id"] + ".json"), record)

    def test_observed_operations(self):
        out = audit(self.root)
        self.assertTrue(out["complete"], out["issues"])
        self.assertEqual(16, out["verified_runs"])
        full = out["arms"]["p1w1d1e1"]
        for field in ("decompose", "writer", "evaluation", "procedure", "reinforced", "context_changed"):
            self.assertEqual(1, full["questions"][field])
            self.assertEqual(0, out["arms"]["p0w0d0e0"]["questions"][field])
        self.assertEqual(0, full["questions"]["citations_changed"])
        self.assertEqual(2, full["stages"]["evaluate"]["calls"])
        self.assertEqual(8, full["stages"]["evaluate"]["input"])
        self.assertEqual(1, full["stages"]["evaluate"]["questions"])
        self.assertEqual(6, full["totals"]["calls"])

    def test_detect_untrustworthy_traces(self):
        def tamper(arm, field, value):
            path = self.root / arm / (self.case["id"] + ".json")
            record = read(path)
            obj = record["run"]
            for key in field[:-1]:
                obj = obj[key]
            obj[field[-1]] = value
            save(path, record)
        tamper("p1w1d1e1", ["result", "plan", "path", "procedure"], False)
        tamper("p0w1d1e1", ["result", "plan", "evidence", "spans", 0, "endByte"], 1)
        tamper("p0w0d0e0", ["activity", 0, "value", "calls", 0, "prompt"], self.case["documents"][0]["text"])
        tamper("p1w0d0e0", ["activity", 0, "value", "calls", 0, "tokens", "input"], -1)
        tamper("p1w0d0e1", ["result", "plan", "rounds", 0, "addedItemIds"], ["unknown"])
        out = audit(self.root)
        self.assertEqual(11, out["verified_runs"])
        self.assertFalse(out["complete"])
        self.assertEqual(5, len(out["issues"]))
        self.assertEqual(0, out["arms"]["p1w0d1e0"]["questions"]["compared_to_baseline"])


if __name__ == "__main__":
    unittest.main()
