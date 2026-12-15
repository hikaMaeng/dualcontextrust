"""Audit an experiment, export per-question evidence and effects, and build the administrator report."""
import argparse
import csv
from collections import Counter, defaultdict
from pathlib import Path

if __package__:
    from .cases import grade
    from .factorial_audit import audit
    from .factorial_report import ARMS, report
    from .run import digest, read, save
else:
    from cases import grade
    from factorial_audit import audit
    from factorial_report import ARMS, report
    from run import digest, read, save


def _safe(value):
    if isinstance(value, str) and value.lstrip().startswith(("+", "-", "=", "@")):
        return "'" + value
    return value


def _cache_index(root, server):
    result = {}
    for file in (root / "cache").glob("*.json"):
        obj = read(file)
        request = obj["request"]
        if obj["address"] != server or digest([server, request]) != file.stem:
            raise ValueError("unexpected cached model input")
        prompt = "\n\n".join(m["content"] for m in request["messages"])
        answer = obj["response"]["choices"][0]["delta"]["content"].rsplit("</think>", 1)[-1].strip()
        key = digest([request["model"], prompt, answer])
        result[key] = file.stem
    return result


def export(root):
    checks = audit(root)
    save(root / "factorial_audit.json", checks)
    if not checks["complete"]:
        raise ValueError("audit incomplete, inspect factorial_audit.json")
    manifest = read(root / "manifest.json")
    chat = manifest["spec"]["config"]["ai"]["chat"]
    cache = _cache_index(root, chat["baseUrl"].rstrip("/") + "/chat/completions")
    rows = []
    used = Counter()
    changes = defaultdict(Counter)
    for case in manifest["cases"]:
        item = case["id"]
        baseline = None
        for arm in ARMS:
            row = read(root / arm / (item + ".json"))
            run, scores = row["run"], row["grade"]
            x = run["result"]
            plan = x["plan"]
            stage = plan["presentation"]
            context = x["context"]
            raw = context.encode()[:stage.get("evidenceBytes")].decode()
            source_ok = grade(case, raw, "", x["coverage"])["context_pass"]
            calls = [c for phase in run["activity"] for c in phase["value"].get("calls", [])]
            for call in calls:
                key = digest([call["model"], call["prompt"], call["response"]])
                if key not in cache:
                    raise ValueError(f"{arm}/{item}/{call['stage']} does not match the saved model response")
                used[cache[key]] += 1
            answer = x["answers"]["after"]["text"]
            drafts = [c["response"] for ph in run["activity"] if ph["phase"].startswith("cite-item:draft:")
                      for c in ph["value"]["calls"] if c["stage"] == "answer"]
            first_ok = grade(case, raw, drafts[0], x["coverage"])["answer_pass"]
            if baseline is None:
                baseline = (scores["answer_pass"], raw, context)
            extra = sum(len(r["addedItemIds"]) for r in plan.get("rounds", []))
            totals = {k: sum(c["tokens"][k] for c in calls) for k in ("input", "output", "reasoning")}
            changes[arm].update(evidence_pass=int(source_ok), answer_gained=int(scores["answer_pass"] and not baseline[0]),
                                answer_lost=int(baseline[0] and not scores["answer_pass"]),
                                raw_changed=int(raw != baseline[1]), evidence_only_bytes=len(raw.encode()),
                                context_tokens=plan["evidence"]["tokenCount"],
                                improved_after_reinforcement=int(extra > 0 and scores["answer_pass"] and not first_ok),
                                regressed_after_reinforcement=int(extra > 0 and not scores["answer_pass"] and first_ok))
            rows.append([item, case["family"], case["domain"], arm, case["query"],
                         ", ".join(case["gold"]["expected"]) or "유보", source_ok, scores["context_pass"],
                         scores["answer_pass"], int(scores["answer_pass"]) - int(baseline[0]),
                         raw != baseline[1], context != baseline[2], x["coverage"], stage["status"],
                         plan.get("evaluation", {}).get("stop", ""), extra, len(calls),
                         *totals.values(), plan["evidence"]["tokenCount"], drafts[0], answer,
                         raw, context[len(raw):].strip()])
    data = report(root)
    if not data["complete"]:
        raise ValueError("missing scores")
    data["observed"] = dict(arms=changes, logical_calls=sum(used.values()), unique_requests=len(used),
                            saved_responses=len(cache))
    save(root / "factorial_report.json", data)
    with (root / "factorial_questions.csv").open("w", encoding="utf-8-sig", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["문항", "유형", "분야", "경로", "질의", "기대값", "원문 통과", "컨텍스트 통과",
                         "답변 통과", "기준 대비 답변 변화", "원문 변경", "컨텍스트 변경", "충족 범위", "해석",
                         "평가 종료", "보강 수", "호출 수", "입력 토큰", "출력 토큰", "추론 토큰",
                         "최종 컨텍스트 토큰", "첫 답변", "최종 답변", "인용 원문", "해석 추가분"])
        writer.writerows([_safe(value) for value in row] for row in rows)
    return data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results_dir", type=Path)
    result = export(parser.parse_args().results_dir)
    print(result["valid_runs"], "runs,", result["observed"]["unique_requests"], "unique model requests")
