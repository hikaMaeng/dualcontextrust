"""Compare two complete paired factorial runs using a frozen grader and model draws."""
import argparse
from collections import Counter, defaultdict
from itertools import combinations
from math import comb
from pathlib import Path

if __package__:
    from .factorial_export import export
    from .factorial_report import ARMS, FACTORS, _interval
    from .run import digest, read, save
else:
    from factorial_export import export
    from factorial_report import ARMS, FACTORS, _interval
    from run import digest, read, save


def exact(won, lost):
    n = won + lost
    return min(1., 2 * sum(comb(n, k) for k in range(min(won, lost) + 1)) / 2**n)


def holm(values):
    adjusted = {}
    high = 0.
    for idx, (k, v) in enumerate(sorted(values.items(), key=lambda pair: pair[1])):
        high = max(high, v * (len(values) - idx))
        adjusted[k] = min(1., high)
    return adjusted


def contrast(values, cases, divisor=1):
    blocks = defaultdict(list)
    for value, case in zip(values, cases, strict=True):
        blocks[(case["family"], case["domain"])].append(value)
    sizes = {len(group) for group in blocks.values()}
    if len(sizes) != 1:
        raise ValueError("expected equally sized family/domain blocks")
    return {"delta": sum(values) / (len(values) * divisor),
            "ci95": _interval(tuple(sorted(values)), divisor),
            "block_ci95": _interval(tuple(sorted(map(sum, blocks.values()))), sizes.pop() * divisor)}


def check_stages(rows, key, counts):
    """Check mediation at fixed question and remaining factor settings."""
    def draft(row):
        return next((c["prompt"], c["response"]) for ph in row["run"]["activity"]
                    if ph["phase"] == "cite-item:draft:0" for c in ph["value"]["calls"]
                    if c["stage"] == "answer")

    for arm in ARMS:
        current = rows[arm]
        final = current["run"]["result"]
        if arm.endswith("e0"):
            control = rows["p0w0" + arm[4:]]["run"]["result"]
            if final["citations"] != control["citations"]:
                raise ValueError(f"presentation changed initial citations: {arm}/{key}")
            counts["citation_checks"] += 1
            continue
        base = rows[arm[:-1] + "0"]
        if draft(current) != draft(base):
            raise ValueError(f"evaluation changed the initial draft: {arm}/{key}")
        counts["draft_checks"] += 1
        prior = base["run"]["result"]
        turns = final["plan"].get("rounds", [])
        attempted = any(t["addedItemIds"] for t in turns)
        reviewed = [t["reinforcement"] for t in turns if "reinforcement" in t]
        extra = sum(c not in prior["citations"] for c in final["citations"])
        if reviewed and (any(t["status"] == "accepted" for t in reviewed) != bool(extra)
                         or any(c not in final["citations"] for c in prior["citations"])):
            raise ValueError(f"admission differs from delivered citations: {arm}/{key}")
        if reviewed and not extra and (final["context"] != prior["context"] or
                final["answers"]["after"]["text"] != prior["answers"]["after"]["text"]):
            raise ValueError(f"retained answer changed: {arm}/{key}")
        counts["attempts"] += int(attempted)
        counts["extra_citations"] += extra
        counts["runs_with_extra"] += int(bool(extra))
        counts["wins"] += int(current["grade"]["answer_pass"] and not base["grade"]["answer_pass"])
        counts["losses"] += int(not current["grade"]["answer_pass"] and base["grade"]["answer_pass"])


def compare(roots, dest):
    old, new = [read(p / "manifest.json") for p in roots]
    if (new.get("paired_baseline") != digest(old) or old["cases"] != new["cases"]
            or old["spec"]["config"]["ai"] != new["spec"]["config"]["ai"]
            or old["grader_sha256"] != new["grader_sha256"]):
        raise ValueError("incompatible baseline")
    for arm in ARMS:
        for spec, improved in [(old, False), (new, True)]:
            node = spec["spec"]["arms"][arm]["request"]["nodes"]["strategy"]["body"]
            if bool(node.get("refined")) != improved:
                raise ValueError("wrong refinement switch")
        if node["answerPrompt"] != old["spec"]["arms"][arm]["request"]["nodes"]["strategy"]["body"]["answerPrompt"]:
            raise ValueError("changed answer policy")
    reports = [export(p) for p in roots]
    audits = [read(p / "factorial_audit.json") for p in roots]
    cases = old["cases"]
    keys = [{f.name for f in (p / "cache").glob("*.json")} for p in roots]
    shared = keys[0] & keys[1]
    for name in shared:
        a, b = [read(p / "cache" / name) for p in roots]
        if a["request"] != b["request"] or a["response"] != b["response"]:
            raise ValueError("model draw differs for the same request")
    out = {"versions": [digest(m) for m in (old, new)], "n": len(cases),
           "cache": {"shared": len(shared), "total": len(keys[0] | keys[1])},
           "method": "new minus old. Pointwise paired bootstrap over questions and over equally sized family-domain blocks. Exact McNemar test with Holm adjustment across 15 non-control arms.",
           "arms": {}, "factors": {}, "checks": {}}
    deltas = {}
    flags = {}
    for arm in ARMS:
        wins, losses, differences = [], [], []
        diagnostics = [Counter(), Counter()]
        types = defaultdict(lambda: [0, 0])
        for c in cases:
            rows = [read(p / arm / (c["id"] + ".json")) for p in roots]
            results = [row["run"]["result"] for row in rows]
            def control(x):
                return (x["context"], x["citations"], x["coverage"],
                        [(x["answers"].get(side) or {}).get("text") for side in ("before", "after")])
            if arm == ARMS[0] and control(results[0]) != control(results[1]):
                raise ValueError("control differs across versions for " + c["id"])
            a, b = [int(row["grade"]["answer_pass"]) for row in rows]
            differences.append(b - a)
            if b != a:
                (wins if b else losses).append(c["id"])
            for i, (x, row, counter) in enumerate(zip(results, rows, diagnostics)):
                grade = row["grade"]
                types[c["family"]][i] += int(grade["answer_pass"])
                if grade["wrong_facts"] and not grade["missing_answer"] and c["gold"]["expected"]:
                    key = digest([c["id"], x["answers"]["after"]["text"]])
                    flags.setdefault(key, dict(id=c["id"], query=c["query"], gold=c["gold"],
                        answer=x["answers"]["after"]["text"], refs=[]))["refs"].append([i, arm])
                plan = x["plan"]
                counter["coverage_" + x["coverage"]] += 1
                counter["required"] += len(plan["evidence"]["requiredIds"])
                counter["optional_search"] += sum(it["id"].startswith("q-d") for it in plan["items"])
                for info in plan["presentation"].get("verification", []):
                    counter["writer_" + info["status"]] += 1
                for turn in plan.get("rounds", []):
                    check = turn.get("reinforcement", {})
                    counter["proposed"] += len((turn.get("evaluation") or {}).get("missing", []))
                    counter["accepted"] += len(check.get("acceptedItemIds", []))
                    counter.update("rejected_" + r["reason"] for r in check.get("rejectedItems", []))
        deltas[arm] = differences
        out["arms"][arm] = dict(**contrast(differences, cases), wins=wins, losses=losses,
            exact_p=exact(len(wins), len(losses)), families=types, diagnostics=diagnostics,
            scores=[r["overall"]["arms"][arm] for r in reports],
            observed=[r["observed"]["arms"][arm] for r in reports],
            cost=[r["arms"][arm]["totals"] for r in audits])
    for arm, p in holm({k: v["exact_p"] for k, v in out["arms"].items() if k != ARMS[0]}).items():
        out["arms"][arm]["holm_p"] = p
    for size in (1, 2, 3, 4):
        for indices in combinations(range(4), size):
            weights = {a: (-1)**sum(a[2*i+1] == "0" for i in indices) for a in ARMS}
            key = "".join(FACTORS[i] for i in indices)
            diffs = [sum(weights[a]*deltas[a][j] for a in ARMS) for j in range(len(cases))]
            divisor = 16 // (2**size)
            means = [sum(weights[a]*r["overall"]["arms"][a]["answer"]["rate"] for a in ARMS) / divisor
                     for r in reports]
            out["factors"][key] = {"means": means, **contrast(diffs, cases, divisor)}
    out["checks"]["mixed_answers"] = list(flags.values())
    for root, version in zip(roots, ("baseline", "improved")):
        counts = Counter()
        for case in cases:
            rows = {a: read(root / a / (case["id"] + ".json")) for a in ARMS}
            check_stages(rows, case["id"], counts)
        out["checks"][version] = counts
    save(dest, out)
    return out


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("baseline", type=Path)
    p.add_argument("candidate", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    summary = compare([args.baseline, args.candidate], args.output)
    print(summary["n"], summary["cache"])
