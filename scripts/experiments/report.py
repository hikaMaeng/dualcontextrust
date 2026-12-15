"""Paired pilot report. Compare only records from the same synthetic question."""

import argparse
import csv
import hashlib
import json
import math
import random
import re
from collections import defaultdict
from pathlib import Path

if __package__:
    from .cases import FAMILIES, cases
    from .audit import audit
    from .run import save, read
else:
    from cases import FAMILIES, cases
    from audit import audit
    from run import save, read


SEED = 1214
REPEATS = 5000


def _case_digest(case):
    return hashlib.sha256(json.dumps(
        case, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode("utf-8")).hexdigest()


def _load(root, arm, manifest, check_current):
    if not re.fullmatch(r"[A-Za-z0-9_-]+", arm):
        raise ValueError("Invalid arm name")
    folder = root / arm
    issues = {"missing": [], "invalid": {}, "errors": [], "extra": []}
    records = {}
    issues["extra"] = sorted(p.name for p in folder.glob("*.json") if p.stem not in manifest)
    for key, case in manifest.items():
        try:
            record = json.loads((folder / f"{key}.json").read_text(encoding="utf-8"))
            if not isinstance(record, dict):
                raise ValueError("not a JSON object")
            if record.get("arm") != arm or record.get("id") != key:
                raise ValueError("id or arm mismatch")
            if "error" not in record:
                raise ValueError("error field absent")
            if record["error"] is not None:
                if not isinstance(record["error"], str) or not record["error"].strip():
                    raise ValueError("invalid error field")
                issues["errors"].append(key)
                continue
            if any(record.get(field) != case[field] for field in ("family", "domain")):
                raise ValueError("case family or domain mismatch")
            digest = record.get("case_digest")
            if not isinstance(digest, str) or not re.fullmatch("[0-9a-f]{64}", digest):
                raise ValueError("invalid case digest")
            if check_current and digest != _case_digest(case):
                raise ValueError("case digest differs from current corpus")
            ms = record.get("elapsed_ms")
            if type(ms) not in (int, float) or not math.isfinite(ms) or ms < 0:
                raise ValueError("invalid elapsed_ms")
            grade = record.get("grade")
            if not isinstance(grade, dict) or any(
                    type(grade.get(metric)) is not bool for metric in ("context_pass", "answer_pass")):
                raise ValueError("invalid grade")
            records[key] = record
        except FileNotFoundError:
            issues["missing"].append(key)
        except (OSError, UnicodeError, json.JSONDecodeError, OverflowError) as exc:
            issues["invalid"][key] = type(exc).__name__
        except ValueError as exc:
            issues["invalid"][key] = str(exc)
    return records, issues


def _interval(deltas):
    # Each cluster includes all matched families from one domain and variant.
    clusters = [(sum(values), len(values)) for values in deltas.values()]
    if len(clusters) < 2:
        return None
    rng = random.Random(SEED)
    estimates = []
    for _ in range(REPEATS):
        sample = rng.choices(clusters, k=len(clusters))
        change = sum(gain for gain, _ in sample)
        count = sum(size for _, size in sample)
        estimates.append(change / count)
    estimates.sort()
    return [estimates[math.ceil(REPEATS * q) - 1] for q in (0.025, 0.975)]


def _timings(rows, keys):
    values = sorted(rows[k]["elapsed_ms"] for k in keys if k in rows)
    return {
        "valid": len(values),
        "p50_ms": values[math.ceil(len(values) * .50) - 1] if values else None,
        "p95_ms": values[math.ceil(len(values) * .95) - 1] if values else None,
    }


def _summarize(manifest, keys, baseline, candidate, pairs):
    paired = [key for key in keys if key in pairs]
    summary = {
        "planned": len(keys),
        "paired": len(paired),
        "unpaired": len(keys) - len(paired),
        "elapsed": {"baseline": _timings(baseline, keys), "candidate": _timings(candidate, keys)},
    }
    for metric in ("context", "answer"):
        field = metric + "_pass"
        before = sum(baseline[k]["grade"][field] for k in paired)
        after = sum(candidate[k]["grade"][field] for k in paired)
        deltas = defaultdict(list)
        changed = {"wrong_to_right": [], "right_to_wrong": []}
        both_right = both_wrong = 0
        for key in paired:
            left, right = baseline[key]["grade"][field], candidate[key]["grade"][field]
            cluster = (manifest[key]["domain"], key.rsplit("-", 1)[-1])
            deltas[cluster].append(int(right) - int(left))
            if left and right:
                both_right += 1
            elif not left and not right:
                both_wrong += 1
            elif right:
                changed["wrong_to_right"].append(key)
            else:
                changed["right_to_wrong"].append(key)
        summary[metric] = {
            "unpaired_inclusive": {
                "baseline_rate": sum(baseline[k]["grade"][field] for k in keys if k in baseline) / len(keys),
                "candidate_rate": sum(candidate[k]["grade"][field] for k in keys if k in candidate) / len(keys),
            },
            "baseline_pass": before,
            "candidate_pass": after,
            "baseline_rate": before / len(keys),
            "candidate_rate": after / len(keys),
            "delta": (after - before) / len(keys),
            "both_right": both_right,
            "both_wrong": both_wrong,
            "wrong_to_right": len(changed["wrong_to_right"]),
            "right_to_wrong": len(changed["right_to_wrong"]),
            "changed_ids": changed,
            "clusters": len(deltas),
            "delta_ci95": _interval(deltas) if len(paired) == len(keys) else None,
        }
    return summary


def report(root, baseline="citations", candidate="guided", check_current=False):
    if baseline == candidate:
        raise ValueError("Two different arm names are required")
    snapshot = Path(root) / "manifest.json"
    snap = read(snapshot) if snapshot.exists() else None
    family_filter = snap.get("family") if snap is not None else None
    if family_filter is not None and family_filter not in FAMILIES:
        raise ValueError("unknown question family")
    manifest = {case["id"]: case for case in cases() if not family_filter or case["family"] == family_filter}
    a, ai = _load(Path(root), baseline, manifest, check_current)
    b, bi = _load(Path(root), candidate, manifest, check_current)
    checks = None
    if snap is not None:
        if snap["cases"] != list(manifest.values()):
            raise ValueError("Use the original corpus and grader to audit this experiment")
        checks = audit(Path(root), baseline, candidate)
        for arm, rows, issues in [(baseline, a, ai), (candidate, b, bi)]:
            for key in list(rows):
                error = checks["issues"].get(f"{arm}/{key}") or checks["issues"].get(arm)
                if error:
                    issues["invalid"][key] = error
                    del rows[key]
    mismatch = sorted(k for k in a.keys() & b.keys() if a[k]["case_digest"] != b[k]["case_digest"])
    paired = (a.keys() & b.keys()) - set(mismatch)
    return {
        "baseline": baseline, "candidate": candidate, "audit": checks,
        "complete": len(paired) == len(manifest) and not ai["extra"] and not bi["extra"],
        "issues": {"baseline": ai, "candidate": bi, "digest_mismatch": mismatch},
        "overall": _summarize(manifest, list(manifest), a, b, paired),
        "families": {
            family: _summarize(manifest, [k for k, c in manifest.items() if c["family"] == family],
                               a, b, paired)
            for family in FAMILIES if not family_filter or family == family_filter
        },
        "methods": {
            "scores": "Fraction of planned questions passing in matched error-free same-digest pairs. "
                      "Unpaired cases give neither arm credit and do not count as transitions. "
                      "unpaired_inclusive gives each arm credit for all its valid results separately.",
            "check_current": check_current,
            "latency": "Nearest rank on valid records by arm, including unpaired runs.",
            "interval": "Percentile interval on paired candidate minus baseline rates. "
                        "Resample domain x variant clusters, retaining all families per cluster. "
                        "Reported only for complete paired scopes. Descriptive for synthetic cases; "
                        "shared templates and unmeasured model variability limit generalization.",
            "bootstrap_seed": SEED, "bootstrap_repeats": REPEATS,
        },
    }


def export_questions(root, result, path):
    """Export only complete pairs, with potential lexical false negatives flagged."""
    if not result["complete"] or not result["audit"]:
        raise ValueError("CSV requires a complete audited run")
    manifest = read(root / "manifest.json")

    def cell(text):
        if isinstance(text, str) and text.lstrip().startswith(("=", "+", "-", "@")):
            return "'" + text
        return text

    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8-sig", newline="") as out:
        writer = csv.writer(out)
        writer.writerow(["문항", "유형", "분야", "질의", "기대값", "동일 인용", "경로", "컨텍스트 통과",
                         "답변 통과", "응답", "해석 상태", "인용수", "모델 호출", "소요(ms)", "원문 근거", "채점 주의"])
        for case in manifest["cases"]:
            rows = [read(root / name / (case["id"] + ".json"))
                    for name in (result["baseline"], result["candidate"])]
            same = rows[0]["run"]["result"]["citations"] == rows[1]["run"]["result"]["citations"]
            for row in rows:
                x = row["run"]["result"]
                g = row["grade"]
                review = case["family"] != "abstain" and not g["answer_pass"] and not g["missing_answer"]
                writer.writerow(map(cell, [
                    case["id"], case["family"], case["domain"], case["query"],
                    ", ".join(case["gold"]["expected"]) or "유보", same, row["arm"],
                    g["context_pass"], g["answer_pass"], x["answers"]["after"]["text"],
                    x["plan"]["presentation"]["status"], len(x["citations"]), row["calls"],
                    row["elapsed_ms"], " | ".join(c["text"] for c in x["citations"]),
                    "정답 표현이 있지만 유보 또는 함정 값도 있음" if review else "",
                ]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results_dir", type=Path)
    parser.add_argument("--baseline", default="citations")
    parser.add_argument("--candidate", default="guided")
    parser.add_argument("--check-current", action="store_true", help="Require current case content digests")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--csv", type=Path, help="Export audited question pairs for manual review")
    args = parser.parse_args()
    if not (args.results_dir / "manifest.json").is_file():
        parser.error("manifest.json is required")
    try:
        result = report(args.results_dir, args.baseline, args.candidate, args.check_current)
    except ValueError as exc:
        parser.error(str(exc))
    if args.output:
        save(args.output, result)
    else:
        print(json.dumps(result, ensure_ascii=False, indent=2, allow_nan=False))
    if args.csv and result["complete"]:
        export_questions(args.results_dir, result, args.csv)
    return 0 if result["complete"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
