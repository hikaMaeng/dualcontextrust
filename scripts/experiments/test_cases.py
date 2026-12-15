import re
import unittest
from collections import Counter

if __package__:
    from .cases import cases, grade
else:
    from cases import cases, grade


class PilotCases(unittest.TestCase):
    def test_balanced_reproducible_and_disjoint(self):
        rows = cases()
        self.assertEqual(rows, cases())
        self.assertEqual(120, len(rows))
        for field in ("query", "id"):
            self.assertEqual(len(rows), len({c[field] for c in rows}))
        groups = Counter((c["family"], c["domain"]) for c in rows)
        self.assertEqual(24, len(groups))
        self.assertEqual({5}, set(groups.values()))
        docs = [doc for c in rows for doc in c["documents"]]
        self.assertEqual(len(docs), len({doc["id"] for doc in docs}))
        for doc in docs:
            self.assertEqual({"id", "revision", "text", "origin", "title"}, doc.keys())
            self.assertRegex(doc["id"], r"^[a-z0-9-]+$")

    def test_reference_answers_and_distractors(self):
        for c in cases():
            with self.subTest(case=c["id"]):
                gold = c["gold"]
                context = "\n".join(d["text"] for d in c["documents"])
                self.assertFalse(set(gold["expected"]) & set(gold["traps"]))
                self.assertFalse(grade(c, context, "", "none")["answer_pass"])
                if c["family"] == "abstain":
                    self.assertFalse(grade(c, context, "확인 불가", "none")["context_pass"])
                    success = grade(c, "", "야간 운영 한도를 확인할 수 없습니다.", "none")
                    self.assertTrue(success["context_pass"])
                    self.assertTrue(success["answer_pass"])
                    self.assertFalse(grade(c, "", "규정이 아닙니다.", "none")["answer_pass"])
                    self.assertFalse(grade(c, "", "자료가 없지만 최대 1명입니다.", "none")["answer_pass"])
                else:
                    answer = ", ".join(gold["expected"])
                    result = grade(c, context, answer, "ok")
                    self.assertTrue(result["context_pass"])
                    self.assertTrue(result["answer_pass"])
                    self.assertFalse(grade(c, "", answer, "partial")["context_pass"])
                    self.assertFalse(grade(c, context, "자료 부족", "ok")["answer_pass"])
                    first = gold["expected"][0]
                    bad = answer.replace(first, "9" + first)
                    self.assertFalse(grade(c, context, bad, "ok")["answer_pass"])
                    formatted = re.sub(r"(\d+)", r"**\1.0** ", answer)
                    self.assertTrue(grade(c, context, formatted, "ok")["answer_pass"])
                    self.assertFalse(grade(c, context, answer + " 또는 " + gold["traps"][0], "ok")["answer_pass"])
                for trap in gold["traps"]:
                    result = grade(c, context, trap, "ok")
                    self.assertFalse(result["answer_pass"])
                    self.assertIn(trap, result["wrong_facts"])

    def test_multidocument_requirements(self):
        for c in cases():
            if c["family"] not in ("parallel", "sequential", "principle"):
                continue
            for doc in c["documents"]:
                self.assertFalse(grade(c, doc["text"], "", "partial")["context_pass"])
            if c["family"] == "principle":
                morning, afternoon = c["gold"]["facts"]
                m, t, n, u = (int(v[:-1]) for v in morning[1:] + afternoon[1:])
                expected = c["gold"]["expected"][0]
                self.assertEqual(m * t + n * u, int(expected[:-1]) * (m + n))
                for doc in c["documents"]:
                    self.assertNotIn(expected, doc["text"])
                self.assertNotEqual((t + u) // 2, int(expected[:-1]))


if __name__ == "__main__":
    unittest.main()
