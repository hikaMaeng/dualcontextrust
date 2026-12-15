"""Run versioned project graph definitions on a frozen, isolated document corpus."""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import hashlib
import json
from pathlib import Path
import random
import re
import subprocess
import sys
import time
import uuid
from urllib.parse import urlsplit

if __package__:
    from .cases import FAMILIES, cases, grade
else:
    from cases import FAMILIES, cases, grade

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def digest(value):
    return hashlib.sha256(json.dumps(
        value, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()).hexdigest()


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def save(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix("." + uuid.uuid4().hex + ".part")
    tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    tmp.replace(path)


def request(case, spec, arm):
    # Never forward labels, question ids, or the answers to the model.
    return {"query": case["query"], "documents": case["documents"],
            "config": spec["config"], "definition": spec["arms"][arm]}


def evaluate(path, case, arm, spec, options, manifest_id):
    t = time.monotonic()
    record = {k: case[k] for k in ("id", "family", "domain")}
    record.update(arm=arm, case_digest=digest(case), manifest_id=manifest_id, error=None)
    try:
        proc = subprocess.run([str(options.binary)], input=json.dumps(request(case, spec, arm)) + "\n",
                              text=True, encoding="utf-8", capture_output=True, timeout=options.timeout)
        if proc.returncode:
            raise RuntimeError(f"engine exit {proc.returncode}: {proc.stderr[-512:]}")
        data = json.loads(proc.stdout)
        record["run"] = data
        if data.get("error"):
            raise RuntimeError(data["error"])
        result = data["result"]
        answer = result["answers"]["after"]
        if answer.get("error") or not (answer["text"] or "").strip():
            raise RuntimeError(answer.get("error") or "missing generated answer")
        if not data.get("revision") or not result["plan"]["path"]["revision"].endswith(data["revision"]):
            raise ValueError("run revision mismatch")
        calls = [call for phase in data["activity"] for call in phase["value"].get("calls", [])]
        if not any(c["stage"] == "answer" and c["ok"] for c in calls):
            raise ValueError("no answer model call")
        if any(not c["ok"] for c in calls):
            raise ValueError("failed model call; inspect activity")
        record["grade"] = grade(case, result["context"], answer["text"], result["coverage"])
        record["calls"] = len(calls)
    except (KeyError, TypeError, ValueError, OSError, RuntimeError, subprocess.TimeoutExpired) as exc:
        record["error"] = str(exc)
    record["elapsed_ms"] = round(1000 * (time.monotonic() - t))
    save(path, record)
    return record


def validate_spec(spec):
    arms = spec["arms"]
    if not isinstance(arms, dict) or not arms or any(
            not re.fullmatch(r"[A-Za-z][A-Za-z0-9_-]{0,47}", name) for name in arms):
        raise ValueError("invalid arm name")
    if len({name.lower() for name in arms}) != len(arms):
        raise ValueError("arm names must be distinct on case-insensitive filesystems")
    endpoint = urlsplit(spec["config"]["ai"]["chat"]["baseUrl"])
    if (endpoint.scheme not in ("http", "https") or endpoint.hostname not in ("127.0.0.1", "::1", "localhost")
            or endpoint.username is not None or endpoint.query or endpoint.fragment):
        raise ValueError("expected a loopback model endpoint without credentials")

    def check(value):
        if isinstance(value, dict):
            for key, child in value.items():
                if re.sub(r"[-_]", "", key.lower()) in ("apikey", "password", "token", "authorization", "secret"):
                    raise ValueError("do not put credentials in an experiment file")
                check(child)
        elif isinstance(value, list):
            for child in value:
                check(child)
    check(spec)


def add_graph(spec, arg):
    arm, separator, path = arg.partition("=")
    if not separator or not arm or not path or arm in spec["arms"]:
        raise ValueError("use --graph NEW_ARM=graph.json with a new name")
    graph = read(Path(path))
    if not isinstance(graph, dict) or not graph or set(graph) - {"request", "researchItem", "release"}:
        raise ValueError("expected one exported graph definition")
    spec["arms"][arm] = graph


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("out", type=Path)
    ap.add_argument("--spec", type=Path, default=HERE / "pilot.json")
    ap.add_argument("--graph", action="append", default=[], metavar="NEW_ARM=graph.json",
                    help="Add a graph exported from the project administrator")
    ap.add_argument("--arm", action="append", help="Run only named arms, repeat for each arm")
    ap.add_argument("--binary", type=Path, default=ROOT / "target/debug/examples" /
                    ("context_experiment.exe" if sys.platform == "win32" else "context_experiment"))
    ap.add_argument("--workers", type=int, choices=range(1, 17), default=3)
    ap.add_argument("--seed", type=int, default=1214)
    ap.add_argument("--timeout", type=int, default=360)
    ap.add_argument("--family", choices=FAMILIES, help="Plan a separate trial for one question family")
    ap.add_argument("--limit", type=int, help="Smoke test a subset of paired cases")
    ap.add_argument("--retry-errors", action="store_true")
    options = ap.parse_args()
    options.binary = options.binary.resolve(strict=True)
    spec = read(options.spec)
    corpus = [c for c in cases() if not options.family or c["family"] == options.family]
    try:
        for extra in options.graph:
            add_graph(spec, extra)
        validate_spec(spec)
        if options.arm:
            spec["arms"] = {name: spec["arms"][name] for name in options.arm}
    except (KeyError, OSError, TypeError, ValueError) as exc:
        ap.error(str(exc))
    if options.limit is not None and not 1 <= options.limit <= len(corpus):
        ap.error("invalid question limit")
    with options.binary.open("rb") as binary:
        binary_sha256 = hashlib.file_digest(binary, "sha256").hexdigest()
    snap = {"format": 1, "spec": spec, "cases": corpus, "seed": options.seed,
            "binary_sha256": binary_sha256,
            "grader_sha256": hashlib.sha256((HERE / "cases.py").read_bytes()).hexdigest()}
    if options.family:
        snap["family"] = options.family
    manifest_id = digest(snap)
    dest = options.out / "manifest.json"
    if dest.exists():
        if digest(read(dest)) != manifest_id:
            ap.error("configuration, binary or corpus changed; choose a new output directory")
    else:
        if options.out.exists() and any(options.out.iterdir()):
            ap.error("output folder must be empty or contain a matching manifest")
        save(dest, snap)
    rng = random.Random(options.seed)
    rng.shuffle(corpus)
    jobs = []
    for case in corpus[:options.limit]:
        arms = list(spec["arms"])
        rng.shuffle(arms)
        for arm in arms:
            path = options.out / arm / (case["id"] + ".json")
            if path.exists():
                existing = read(path)
                if (existing.get("manifest_id"), existing.get("case_digest"), existing.get("arm")) != (
                        manifest_id, digest(case), arm):
                    ap.error(f"unexpected record: {path}")
                if not existing.get("error") or not options.retry_errors:
                    if existing.get("error"):
                        ap.error(f"previous error: {path}; retry with --retry-errors")
                    continue
                save(options.out / "attempts" / arm / (case["id"] + "-" + uuid.uuid4().hex + ".json"), existing)
            jobs.append((path, case, arm))
    failed = 0
    print(f"{len(jobs)} runs, manifest={manifest_id}", flush=True)
    with ThreadPoolExecutor(options.workers) as pool:
        tasks = [pool.submit(evaluate, *job, spec, options, manifest_id) for job in jobs]
        for i, task in enumerate(as_completed(tasks), 1):
            result = task.result()
            if result["error"]:
                failed += 1
            print(i, result["arm"], result["id"], result["elapsed_ms"],
                  result["error"] or result["grade"]["answer_pass"], flush=True)
    return int(failed > 0)


if __name__ == "__main__":
    raise SystemExit(main())
