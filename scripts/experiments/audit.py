"""Audit a completed pilot separately from semantic scoring. Does not call a model."""
import argparse
import collections
import hashlib
import json
import re
from pathlib import Path

if __package__:
    from .cases import grade
    from .run import digest, read, save
else:
    from cases import grade
    from run import digest, read, save


def verify(record, case, arm, manifest_id, model):
    if not isinstance(record, dict):
        raise ValueError("expected a record object")
    if (record["id"],record["arm"],record["manifest_id"],record["case_digest"]) != (
            case["id"],arm,manifest_id,digest(case)) or record["error"]:
        raise ValueError("record identity or execution error")
    run = record["run"]
    result = run["result"]
    path = result["plan"]["path"]
    evidence = result["plan"]["evidence"]
    if not path["revision"].endswith("/project-graph/" + run["revision"]):
        raise ValueError("revision mismatch")
    body = result["context"]
    encoded = body.encode()
    if hashlib.sha256(encoded).hexdigest() != evidence["contentDigest"]:
        raise ValueError("context digest mismatch")
    if len(result["citations"]) != len(evidence["spans"]):
        raise ValueError("citation count mismatch")
    docs = {(d["id"],d["revision"]): d["text"].encode() for d in case["documents"]}
    for c, span in zip(result["citations"], evidence["spans"]):
        original = docs[c["document_id"],c["revision"]]
        quote = c["text"].encode()
        if ((span["source"],span["revision"],span["sourceStartByte"],span["sourceEndByte"]) !=
                (c["document_id"],c["revision"],c["start_byte"],c["end_byte"])
                or not 0 <= c["start_byte"] < c["end_byte"] <= len(original)
                or not 0 <= span["startByte"] < span["endByte"] <= len(encoded)
                or original[c["start_byte"]:c["end_byte"]] != quote
                or encoded[span["startByte"]:span["endByte"]] != quote):
            raise ValueError("invalid source span")
    phases = run["activity"]
    calls = [call for phase in phases for call in phase["value"].get("calls", [])]
    if len(calls) != record["calls"] or not calls or any(not c["ok"] or c["model"] != model for c in calls):
        raise ValueError("unexpected model call")
    drafts = [c for phase in phases if phase["phase"].startswith("cite-item:draft:")
              for c in phase["value"]["calls"] if c["stage"] == "answer"]
    if not drafts or drafts[-1]["truncated"] or body not in drafts[-1]["prompt"]:
        raise ValueError("delivered context differs from draft input")
    answer = result["answers"]["after"]["text"]
    if answer != drafts[-1]["response"] or record["grade"] != grade(case, body, answer, result["coverage"]):
        raise ValueError("answer or grade mismatch")
    return run, calls, digest(drafts[-1]['prompt'])


def audit(root, baseline="citations", candidate="guided"):
    manifest = read(root / "manifest.json")
    identifier = digest(manifest)
    if hashlib.sha256(Path(__file__).with_name("cases.py").read_bytes()).hexdigest() != manifest["grader_sha256"]:
        raise ValueError("grader changed, use the archived cases.py")
    model = manifest["spec"]["config"]["ai"]["chat"]["model"]
    if any(not re.fullmatch(r"[A-Za-z][A-Za-z0-9_-]{0,47}", arm) for arm in (baseline, candidate)):
        raise ValueError("invalid arm name")
    if any(not re.fullmatch(r"[A-Za-z0-9_-]+", case["id"]) for case in manifest["cases"]):
        raise ValueError("invalid case id")
    if baseline == candidate or {baseline,candidate} - manifest["spec"]["arms"].keys():
        raise ValueError("choose two distinct arms in manifest")
    out = {"manifest_id":identifier,"model":model,"issues":{},"arms":{}}
    groups = collections.defaultdict(dict)
    for arm in (baseline,candidate):
        totals = collections.Counter()
        statuses = collections.Counter()
        omissions = collections.Counter()
        stages = collections.Counter()
        revisions = set()
        for case in manifest["cases"]:
            key = case["id"]
            try:
                row = read(root / arm / f"{key}.json")
                run,calls,prompt_digest = verify(row,case,arm,identifier,model)
                x = run["result"]
                status = x["plan"]["presentation"]["status"]
                reasons = [item["reason"] for item in x["plan"]["evidence"]["omitted"]]
                if not isinstance(status, str) or any(not isinstance(r, str) for r in reasons):
                    raise ValueError("invalid evidence trace")
                for call in calls:
                    if not isinstance(call["stage"], str) or any(
                            type(call["tokens"].get(k) or 0) is not int for k in ("input","output","reasoning")):
                        raise ValueError("invalid call metadata")
            except (AttributeError, KeyError, IndexError, TypeError, ValueError, OSError) as exc:
                out["issues"][arm + "/" + key] = str(exc)
                continue
            revisions.add(run["revision"])
            totals.update(runs=1,calls=len(calls),citations=len(x["citations"]))
            statuses[status] += 1
            omissions.update(reasons)
            for call in calls:
                stages[call["stage"]] += 1
                for k in ("input","output","reasoning"):
                    totals[k] += call["tokens"].get(k) or 0
            groups[key][arm] = (digest(x["citations"]),row["grade"]["answer_pass"],
                                x["plan"]["presentation"]["status"],prompt_digest)
        if len(revisions) > 1:
            out["issues"][arm] = "expected one graph revision"
        out["arms"][arm] = dict(totals=totals,presentation=statuses,omissions=omissions,
                                stages=stages,revisions=sorted(revisions))
    strata = collections.defaultdict(collections.Counter)
    prompt_pairs = collections.Counter()
    for group in groups.values():
        if len(group) != 2:
            continue
        a,b = group[baseline],group[candidate]
        if a[3] == b[3]:
            prompt_pairs.update(pairs=1, changed_grade=int(a[1] != b[1]))
        label = ("different_citations" if a[0] != b[0] else
                 "same_with_note" if b[2] == "included" else "same_without_note")
        strata[label].update(pairs=1,baseline_pass=int(a[1]),candidate_pass=int(b[1]),
                            improved=int(b[1] and not a[1]),regressed=int(a[1] and not b[1]))
    out["strata"] = dict(strata)
    out["identical_final_prompt"] = dict(prompt_pairs)
    return out


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results_dir",type=Path)
    parser.add_argument("--baseline",default="citations")
    parser.add_argument("--candidate",default="guided")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    data = audit(args.results_dir,args.baseline,args.candidate)
    if args.output:
        save(args.output, data)
    else:
        print(json.dumps(data,ensure_ascii=False,indent=2))
    raise SystemExit(int(bool(data["issues"])))
