"""Verify P/W/D/E traces locally and count observed, not merely enabled, operations."""

import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
from urllib.parse import urlsplit

if __package__:
    from .audit import verify
    from .factorial_report import ARMS, validate
    from .run import digest, read, save
else:
    from audit import verify
    from factorial_report import ARMS, validate
    from run import digest, read, save


def _strategy(graph, path, arm):
    p, w, d, e = (bit == "1" for bit in arm[1::2])
    mode = "reevaluate" if e else "decompose" if d else "classic"
    writer = "active" if w else "citations"
    if (path["procedure"] is not p or path["decompose"] is not d
            or path["mode"] != mode or path["writer"] != writer
            or (path["writerId"] is not None) != w):
        raise ValueError("effective path differs from arm")
    matches = [node["body"] for node in graph["request"]["nodes"].values()
               if node["body"]["implementation"] == "context-path.v1"
               and node["body"]["name"] == path["name"]]
    if len(matches) != 1:
        raise ValueError("expected one matching graph path")
    policy = matches[0]
    if any(policy.get(k) != path[k] for k in ("procedure", "decompose", "writer", "mode")):
        raise ValueError("effective path differs from manifest")
    if policy.get("refined") != path.get("refined"):
        raise ValueError("refinement differs from manifest")
    return policy


def _check_draft(run, policy, query):
    result = run["result"]
    body = result["context"]
    template = policy.get("answerPrompt")
    if template is not None:
        if "{{context}}" not in template:
            raise ValueError("answer template omits context")
        fields = {"query": query, "context": body}
        user_message = re.sub(r"\{\{(.*?)\}\}", lambda m: fields.get(m[1], ""), template, flags=re.S)
        suffix = "\n\n" + user_message
    else:
        suffix = f"<query>\n{query}\n</query>\n\n<evidence>\n{body}\n</evidence>"
    drafts = [call for phase in run["activity"] if phase["phase"].startswith("cite-item:draft:")
              for call in phase["value"]["calls"] if call["stage"] == "answer"]
    if not drafts[-1]["prompt"].endswith(suffix):
        raise ValueError("final draft did not receive exact rendered context")
    return len(drafts)


def _calls(calls):
    stages = defaultdict(Counter)
    for call in calls:
        stage = call["stage"]
        if not isinstance(stage, str) or not stage:
            raise ValueError("missing model stage")
        server = urlsplit(call["server"])
        if server.scheme not in ("http", "https") or server.hostname not in ("localhost", "127.0.0.1", "::1"):
            raise ValueError("expected loopback proxy")
        tokens = call["tokens"]
        stages[stage]["calls"] += 1
        if tokens["source"] != "server":
            stages[stage]["non_server_usage_calls"] += 1
        for key in ("input", "output", "reasoning"):
            if type(tokens[key]) is not int or tokens[key] < 0:
                raise ValueError("invalid token usage")
            stages[stage][key] += tokens[key]
    return stages


def _one(row, case, arm, manifest_id, model, graph):
    if any(row[key] != case[key] for key in ("family", "domain")) or row["error"] is not None:
        raise ValueError("invalid case metadata or execution error")
    run, calls, prompt_digest = verify(row, case, arm, manifest_id, model)
    result = run["result"]
    plan = result["plan"]
    path = plan["path"]
    policy = _strategy(graph, path, arm)
    drafts = _check_draft(run, policy, case["query"])
    stages = _calls(calls)
    nodes = {event["node"] for event in run["events"]}
    rounds = plan.get("rounds", [])
    additions = [key for turn in rounds for key in turn["addedItemIds"]]
    if len(set(additions)) != len(additions) or not set(additions) <= {item["id"] for item in plan["items"]}:
        raise ValueError("unknown or duplicate reinforcement item")
    reinforced = sum(bool(turn["addedItemIds"]) for turn in rounds)
    retained = 0
    for turn in rounds:
        if not policy.get("refined") or not turn["addedItemIds"]:
            continue
        decision = turn["reinforcement"]
        accepted = decision["acceptedItemIds"]
        rejected = [r["id"] for r in decision["rejectedItems"]]
        if (sorted(accepted + rejected) != sorted(turn["addedItemIds"])
                or sorted(t["itemId"] for t in decision["targets"]) != sorted(turn["addedItemIds"])
                or decision["status"] != ("accepted" if accepted else "retained")):
            raise ValueError("inconsistent reinforcement decision")
        retained += not accepted
    if drafts != 1 + reinforced - retained:
        raise ValueError("unexpected draft count after reinforcement")
    selected = any(pair["procedureId"] is not None for pair in result["pairs"])
    presentation = plan["presentation"]
    status = presentation["status"]
    encoded = result["context"].encode()
    end = presentation.get("evidenceBytes", len(encoded))
    added = presentation.get("addedBytes", 0)
    if (not 0 <= end <= len(encoded) or end + added != len(encoded)
            or (status == "included") != (added > 0)
            or any(span["endByte"] > end for span in plan["evidence"]["spans"])):
        raise ValueError("presentation overlaps citations or has invalid lengths")
    note = encoded[end:].decode()
    counts = {
        "decompose": "cited-plan" in stages,
        "writer": "writer" in stages,
        "writer_node": "context-writer" in nodes,
        "writer_failed": bool(presentation.get("writerFailed")),
        "procedure_node": "procedure-select" in nodes,
        "procedure": selected,
        "procedure_in_context": "프로시저:" in note,
        "evaluation": "evaluate" in stages,
        "evaluated": bool(rounds),
        "reinforced": bool(additions),
        "retained": bool(retained),
        "interpretation_in_context": status == "included",
        "empty_context": not encoded,
    }
    if ((not path["procedure"] and (selected or counts["procedure_node"]))
            or (not path["decompose"] and counts["decompose"])
            or (path["writer"] == "citations" and counts["writer"])
            or ((path["mode"] == "reevaluate") != counts["evaluation"])):
        raise ValueError("unexpected stages for selected factors")
    meta = {"runs": 1, "citations": len(result["citations"]), "drafts": drafts,
            "rounds": len(rounds), "added_items": len(additions), "reinforcement_rounds": reinforced,
            "retained_rounds": retained}
    return {
        "counts": counts, "totals": meta, "stages": stages, "revision": run["revision"],
        "presentation": status, "stop": plan["stop"],
        "evaluation_stop": plan.get("evaluation", {}).get("stop", "off"),
        "fingerprints": (digest(result["context"]), digest(result["citations"]), prompt_digest),
    }


def audit(root):
    root = Path(root)
    manifest = read(root / "manifest.json")
    validate(manifest)
    identifier = digest(manifest)
    if hashlib.sha256(Path(__file__).with_name("cases.py").read_bytes()).hexdigest() != manifest["grader_sha256"]:
        raise ValueError("grader changed, use the archived cases.py")
    spec = manifest["spec"]
    model = spec["config"]["ai"]["chat"]["model"]
    out = {"manifest_id": identifier, "model": model, "issues": {}, "arms": {},
           "baseline": ARMS[0], "planned_runs": len(ARMS) * len(manifest["cases"]),
           "usage_basis": "Logical model calls and tokens, including exact-request cache hits. "
                          "Reasoning tokens may be included in output tokens."}
    baseline = {}
    for arm in ARMS:
        totals, questions, statuses, stops, evaluation_stops = (Counter() for _ in range(5))
        stages = defaultdict(Counter)
        revisions = set()
        changed = []
        for case in manifest["cases"]:
            key = case["id"]
            try:
                row = read(root / arm / f"{key}.json")
                observed = _one(row, case, arm, identifier, model, spec["arms"][arm])
                for field in ("revision", "presentation", "stop", "evaluation_stop"):
                    if not isinstance(observed[field], str):
                        raise ValueError("invalid trace " + field)
            except (AttributeError, KeyError, IndexError, ValueError, TypeError, OSError) as exc:
                out["issues"][arm + "/" + key] = str(exc)
                continue
            revisions.add(observed["revision"])
            totals.update(observed["totals"])
            questions.update({k: int(v) for k, v in observed["counts"].items()})
            statuses[observed["presentation"]] += 1
            stops[observed["stop"]] += 1
            evaluation_stops[observed["evaluation_stop"]] += 1
            for stage, counts in observed["stages"].items():
                stages[stage].update(counts)
                stages[stage]["questions"] += 1
                totals.update(counts)
            actual = observed["fingerprints"]
            if arm == ARMS[0]:
                baseline[key] = actual
            if key in baseline:
                questions["compared_to_baseline"] += 1
                for i, name in enumerate(("context", "citations", "prompt")):
                    questions[name + "_changed"] += int(actual[i] != baseline[key][i])
                if actual[0] != baseline[key][0]:
                    changed.append(key)
        if len(revisions) > 1:
            out["issues"][arm] = "graph revision varied across questions"
        out["arms"][arm] = {
            "totals": totals, "questions": questions, "stages": stages,
            "context_changed_ids": changed, "revisions": sorted(revisions),
            "presentation": statuses, "stop": stops, "evaluation_stop": evaluation_stops,
        }
    out["verified_runs"] = sum(x["totals"]["runs"] for x in out["arms"].values())
    out["complete"] = not out["issues"] and out["verified_runs"] == out["planned_runs"]
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results_dir", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    try:
        result = audit(args.results_dir)
    except (KeyError, TypeError, ValueError, OSError) as exc:
        parser.error(str(exc))
    if args.output:
        target = args.output.resolve()
        if (target == (args.results_dir / "manifest.json").resolve()
                or any(target.is_relative_to((args.results_dir / arm).resolve()) for arm in ARMS)):
            parser.error("Report path overlaps experimental records")
        save(args.output, result)
    else:
        print(json.dumps(result, ensure_ascii=False, indent=2))
    return int(not result["complete"])


if __name__ == "__main__":
    raise SystemExit(main())
