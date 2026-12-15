"""Analyze complete paired P x W x D x E experiment runs without calling a model."""

import argparse
from collections import defaultdict
from functools import lru_cache
from itertools import combinations, product
import json
from pathlib import Path
import random
import re

if __package__:
    from .run import digest, read, save
else:
    from run import digest, read, save


FACTORS = "pwde"
ARMS = tuple("".join(f + bit for f, bit in zip(FACTORS, bits))
             for bits in product("01", repeat=len(FACTORS)))
METRICS = ("context", "answer")
SEED = 1214
REPEATS = 5000


def validate(manifest):
    arms = manifest["spec"]["arms"]
    if not isinstance(arms, dict) or set(arms) != set(ARMS):
        raise ValueError("Expected the 16 arms p0w0d0e0 through p1w1d1e1")
    cases = manifest["cases"]
    if not isinstance(cases, list) or not cases:
        raise ValueError("Expected a nonempty manifest case list")
    seen = set()
    for case in cases:
        key = case["id"]
        if not re.fullmatch(r"[A-Za-z0-9_-]+", key) or key.lower() in seen:
            raise ValueError("Invalid or duplicate case ID")
        seen.add(key.lower())
        for name in ("family", "domain"):
            if not isinstance(case[name], str) or not case[name].strip():
                raise ValueError("Missing case " + name)


def _load(root, manifest, identifier):
    issues = {"missing": [], "errors": [], "invalid": {}, "extra": []}
    expected = {case["id"]: digest(case) for case in manifest["cases"]}
    data = {}
    for arm in ARMS:
        scores = {}
        for path in sorted((root / arm).glob("*.json")):
            if path.stem not in expected:
                issues["extra"].append(f"{arm}/{path.name}")
        for case in manifest["cases"]:
            key = case["id"]
            label = f"{arm}/{key}"
            try:
                row = read(root / arm / f"{key}.json")
                if (row["arm"], row["manifest_id"], row["case_digest"]) != (
                        arm, identifier, expected[key]):
                    raise ValueError("arm or digest mismatch")
                if any(row[k] != case[k] for k in ("id", "family", "domain")):
                    raise ValueError("case identity mismatch")
                if row["error"] is not None:
                    issues["errors"].append(label)
                    continue
                score = {m: row["grade"][m + "_pass"] for m in METRICS}
                if any(type(x) is not bool for x in score.values()):
                    raise ValueError("grade must contain booleans")
                scores[key] = score
            except FileNotFoundError:
                issues["missing"].append(label)
            except (OSError, ValueError, TypeError, KeyError) as exc:
                issues["invalid"][label] = str(exc)
        data[arm] = scores
    return data, issues


@lru_cache(maxsize=2048)
def _interval(sorted_deltas, divisor):
    # Sorting allows contrasts with identical empirical distributions to share draws.
    n = len(sorted_deltas)
    if sorted_deltas[0] == sorted_deltas[-1]:
        return [sorted_deltas[0] / divisor] * 2
    rng = random.Random(SEED)
    estimates = sorted(sum(rng.choices(sorted_deltas, k=n)) for _ in range(REPEATS))
    return [estimates[i - 1] / (n * divisor) for i in (REPEATS // 40, REPEATS * 39 // 40)]


def _contrast(scores, ids, weights, divisor):
    result = {}
    for metric in METRICS:
        differences = [
            sum(sign * scores[arm][key][metric] for arm, sign in weights.items())
            for key in ids
        ]
        wins = [key for key, diff in zip(ids, differences) if diff > 0]
        losses = [key for key, diff in zip(ids, differences) if diff < 0]
        result[metric] = {
            "delta": sum(differences) / (len(ids) * divisor),
            "ci95": _interval(tuple(sorted(differences)), divisor),
            "wins": len(wins), "losses": len(losses), "ties": len(ids) - len(wins) - len(losses),
            "win_ids": wins, "loss_ids": losses,
        }
    return result


def summarize(scores, ids):
    n = len(ids)
    arms = {}
    for arm in ARMS:
        arms[arm] = {}
        for metric in METRICS:
            passed = sum(scores[arm][key][metric] for key in ids)
            arms[arm][metric] = {"passed": passed, "rate": passed / n}
    pairs = {f"{left}->{right}": _contrast(scores, ids, {right: 1, left: -1}, 1)
             for left, right in combinations(ARMS, 2)}
    standalone = {}
    effects = {}
    interactions = {}
    for i, factor in enumerate(FACTORS):
        single = ARMS[1 << (3 - i)]
        standalone[factor] = pairs[f"{ARMS[0]}->{single}"]
        signs = {arm: 1 if arm[i * 2 + 1] == "1" else -1 for arm in ARMS}
        effects[factor] = _contrast(scores, ids, signs, 8)
    for i, j in combinations(range(4), 2):
        signs = {arm: 1 if arm[i * 2 + 1] == arm[j * 2 + 1] else -1 for arm in ARMS}
        interactions[FACTORS[i] + FACTORS[j]] = _contrast(scores, ids, signs, 4)
    return {"n": n, "arms": arms, "pairs": pairs, "standalone": standalone,
            "effects": effects, "interactions": interactions}


def report(root):
    root = Path(root)
    manifest = read(root / "manifest.json")
    validate(manifest)
    identifier = digest(manifest)
    scores, issues = _load(root, manifest, identifier)
    result = {
        "manifest_id": identifier, "complete": not any(issues.values()), "issues": issues,
        "planned_runs": len(manifest["cases"]) * len(ARMS),
        "valid_runs": sum(len(rows) for rows in scores.values()),
        "overall": None, "families": {},
        "methods": {
            "pairs": "right minus left pass rate in the key left->right",
            "standalone": "exactly one factor on versus p0w0d0e0",
            "effects": "on minus off averaged over the eight settings of other factors",
            "interactions": "11 - 10 - 01 + 00 averaged over four settings of other factors",
            "wins": "positive question-level contrast; for interactions this is the sign of the difference of differences",
            "interval": "Pointwise percentile bootstrap of paired question-level contrasts. "
                        "Questions retain all 16 outcomes. Shared templates and model variability are not modeled. "
                        "Exploratory intervals, no multiple comparison adjustment.",
            "bootstrap_seed": SEED, "bootstrap_repeats": REPEATS,
        },
    }
    if result["complete"]:
        groups = defaultdict(list)
        for case in manifest["cases"]:
            groups[case["family"]].append(case["id"])
        result["overall"] = summarize(scores, [case["id"] for case in manifest["cases"]])
        result["families"] = {family: summarize(scores, ids) for family, ids in groups.items()}
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results_dir", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    try:
        data = report(args.results_dir)
    except (KeyError, TypeError, ValueError, OSError) as exc:
        parser.error(str(exc))
    if args.output:
        target = args.output.resolve()
        if (target == (args.results_dir / "manifest.json").resolve()
                or any(target.is_relative_to((args.results_dir / arm).resolve()) for arm in ARMS)):
            parser.error("Choose a report path outside arm directories and distinct from manifest.json")
        save(args.output, data)
    else:
        print(json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False))
    return int(not data["complete"])


if __name__ == "__main__":
    raise SystemExit(main())
