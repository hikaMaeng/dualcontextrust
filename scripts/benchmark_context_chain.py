"""Compare DualContext HTTP/MCP deployments on the same synthetic corpus and model."""

import argparse
import atexit
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass
from datetime import datetime, timezone
import hashlib
from http.cookiejar import CookieJar
import ipaddress
import json
import math
import os
from pathlib import Path
import random
import re
import secrets
from time import perf_counter, sleep
import unicodedata
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlsplit
from urllib.request import (
    HTTPRedirectHandler,
    HTTPCookieProcessor,
    ProxyHandler,
    Request,
    build_opener,
)


PRODUCTION_PORTS = {18080, 18081, 18083}
MCP_FIELD = re.compile(r"\b([a-z_]+)=([a-z0-9]+)\b")
SESSIONS = {}


@dataclass(frozen=True)
class Gold:
    document: str
    phrase: str


@dataclass(frozen=True)
class Case:
    name: str
    query: str
    coverage: tuple[str, ...]
    required: tuple[Gold, ...] = ()
    forbidden: tuple[str, ...] = ()


CORPUS = {
    "meridian-deployment": ("Meridian upload reference", "The current production release of Meridian is v3."),
    "meridian-limits": (
        "Meridian upload reference",
        "| Release | Meridian file upload limit |\n| --- | --- |\n| v2 | 32 MiB |\n| v3 | 64 MiB |",
    ),
    "norbit-retention": ("Norbit log retention", "Norbit audit records are retained for 7 days."),
    "norbit-distractor": ("Norbit log retention", "Norbit billing summaries are retained for 90 days."),
    "arctic-heartbeat": ("Arctic devices", "The Arctic device heartbeat interval is 19 seconds."),
    "pelican-quarantine": ("Pelican quarantine", "The Pelican message quarantine duration is 13 hours."),
    "mosaic-signed": ("Mosaic policy A", "The Mosaic edge token lifetime is 17 minutes."),
    "mosaic-conflict": ("Mosaic policy B", "The Mosaic edge token lifetime is 61 minutes."),
    "lantern-production": (
        "Lantern concurrency by environment",
        "Lantern's production concurrency limit is 23 simultaneous sessions.\n\n"
        "Lantern's sandbox concurrency limit is 59 simultaneous sessions.",
    ),
    "haesol": ("해솔 운영 기준", "시행 안내 🧭 é\r\n해솔 감사 로그의 보관 기간은 11일입니다.\r\n"),
    "birch-rotation": (
        "Birch key rotation",
        "Overview: " + " ".join(f"irrelevant placeholder {index}" for index in range(430))
        + "\n\nBirch key rotation takes place every 37 days.",
    ),
}

CASES = (
    Case("active_release_join", "What is the current production file upload limit for Meridian?", ("ok",),
         (Gold("meridian-deployment", "The current production release of Meridian is v3."),
          Gold("meridian-limits", "| v3 | 64 MiB |")), ("32 MiB",)),
    Case("explicit_version", "What is the Meridian v2 file upload limit?", ("ok",),
         (Gold("meridian-limits", "| v2 | 32 MiB |"),), ("64 MiB",)),
    Case("wrong_claim_distractor", "How long are Norbit audit records retained?", ("ok",),
         (Gold("norbit-retention", "Norbit audit records are retained for 7 days."),), ("90 days",)),
    Case("independent_requirements", "What is the Arctic device heartbeat interval and what is the Pelican message quarantine duration?", ("ok",),
         (Gold("arctic-heartbeat", "The Arctic device heartbeat interval is 19 seconds."),
          Gold("pelican-quarantine", "The Pelican message quarantine duration is 13 hours."))),
    Case("conflicting_sources", "What is the Mosaic edge token lifetime?", ("none", "partial")),
    Case("unsupported_question", "What is the Zephyr teleportation quota?", ("none",)),
    Case("same_property_different_scope", "What is Lantern's production concurrency limit?", ("ok",),
         (Gold("lantern-production", "Lantern's production concurrency limit is 23 simultaneous sessions."),),
         ("59 simultaneous sessions",)),
    Case("utf8_offsets", "해솔 감사 로그의 보관 기간은 며칠인가요?", ("ok",),
         (Gold("haesol", "해솔 감사 로그의 보관 기간은 11일입니다."),)),
    Case("context_budget", "How often does Birch key rotation take place?", ("ok",),
         (Gold("birch-rotation", "Birch key rotation takes place every 37 days."),)),
)


class BenchError(RuntimeError):
    pass


class RejectRedirects(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def fetch(base, path, timeout, method="GET", body=None, expected=(200,)):
    contents = json.dumps(body, ensure_ascii=False).encode("utf-8") if body is not None else None
    request = Request(base + path, data=contents, method=method, headers={
        "Accept": "application/json",
        "Content-Type": "application/json",
        "Origin": base,
    })
    opener = SESSIONS.get(base) or build_opener(ProxyHandler({}), RejectRedirects())
    try:
        with opener.open(request, timeout=timeout) as response:
            if response.status not in expected:
                raise BenchError(f"{method} {path} returned HTTP {response.status}")
            response_body = response.read()
            return json.loads(response_body) if response_body else None
    except HTTPError as error:
        raise BenchError(f"{method} {path} returned HTTP {error.code}") from error
    except (TimeoutError, URLError, ValueError) as error:
        raise BenchError(f"{method} {path} failed: {type(error).__name__}") from error


def check_url(url, *, origin_only):
    parsed = urlsplit(url)
    if (
        parsed.scheme not in ("http", "https") or not parsed.hostname
        or parsed.username or parsed.password or parsed.query or parsed.fragment
        or (origin_only and parsed.path not in ("", "/"))
    ):
        raise ValueError("Use an HTTP(S) URL without credentials, query, or fragment")
    return parsed


def open_session(name, base):
    prefix = f"DC_BENCHMARK_{name}_"
    email = os.environ.get(prefix + "EMAIL")
    password = os.environ.get(prefix + "PASSWORD")
    if not email and not password:
        return
    if not email or not password:
        raise BenchError(f"Set both {prefix}EMAIL and {prefix}PASSWORD")
    parsed = check_url(base, origin_only=True)
    if parsed.scheme != "https" and parsed.hostname not in ("localhost", "127.0.0.1", "::1"):
        raise BenchError("Use HTTPS or loopback HTTP for benchmark credentials")
    SESSIONS[base] = build_opener(ProxyHandler({}), RejectRedirects(), HTTPCookieProcessor(CookieJar()))
    fetch(base, "/api/auth/login", 10, "POST", {"email": email, "password": password})

    def logout():
        try:
            fetch(base, "/api/auth/logout", 5, "POST", expected=(204,))
        except BenchError:
            pass

    atexit.register(logout)


def endpoint(value, allow_production):
    name, delimiter, url = value.partition("=")
    if not delimiter or not re.fullmatch(r"[a-zA-Z0-9_-]{1,24}", name):
        raise ValueError("Endpoint must be NAME=http://HOST:PORT")
    parsed = check_url(url, origin_only=True)
    port = parsed.port or {"http": 80, "https": 443}[parsed.scheme]
    try:
        loopback = ipaddress.ip_address(parsed.hostname).is_loopback
    except ValueError:
        loopback = parsed.hostname == "localhost"
    if (not loopback or port in PRODUCTION_PORTS) and not allow_production:
        raise ValueError("Benchmark endpoints must be isolated loopback ports; --allow-production is explicit opt-in")
    return name, url.rstrip("/")


def configure(base, project, options):
    fetch(base, "/api/project-catalog", 10, "POST",
          {"id": project, "name": "Context-chain benchmark " + project}, expected=(202,))
    until = perf_counter() + 45
    health = f"/projects/{project}/health"
    while True:
        try:
            fetch(base, health, 5)
            break
        except BenchError:
            if perf_counter() >= until:
                raise
            sleep(0.5)
    root = f"/api/projects/{project}"
    current = fetch(base, root + "/settings", 10)
    config = {
        "researchers": [{
            "id": 1, "name": "Benchmark document search", "type": "documents",
            "enabled": True, "groupId": 1, "config": {"topK": 12},
        }],
        "groups": [{"id": 1, "name": "Benchmark documents", "routerId": 1}],
        "routers": [{"id": 1, "name": "Benchmark routing", "stage": {
            "steps": [{"type": "keyword", "topK": 1}],
        }}],
        "routing": {"split": {"method": "none"}},
        "writers": [{
            "id": 1, "name": "Benchmark writer", "engine": options.writer,
            "mode": "batch", "prompt": "", "active": True,
        }],
        "plan": {"dedupe": "name", "gapCheck": "on", "maxLevels": 2,
                 "maxNeedsPerItem": 2, "maxItems": 6},
        "ai": {"chat": {
            "baseUrl": options.model_url, "model": options.model, "contextTokens": options.context_tokens,
        }},
    }
    saved = fetch(base, root + "/settings", 10, "PUT", {"revision": current["revision"], "config": config})
    chat = saved["config"]["ai"]["chat"]
    if chat["model"] != options.model or chat["baseUrl"].rstrip("/") != options.model_url.rstrip("/"):
        raise BenchError(f"{project} did not persist the selected model configuration")
    for doc_id, (title, text) in CORPUS.items():
        fetch(base, root + "/documents", 10, "POST", {
            "id": doc_id, "revision": "r1", "title": title, "origin": "urn:benchmark:" + doc_id, "text": text,
        }, expected=(200, 201, 204))
    if options.model not in fetch(base, root + "/models?kind=chat", 20):
        raise BenchError(f"{project} cannot see the selected model on the configured server")


def normalize(text):
    return " ".join(unicodedata.normalize("NFC", text).casefold().split())


def valid_citation(citation):
    doc_id = citation.get("document_id")
    if doc_id not in CORPUS or citation.get("revision") != "r1" or citation.get("origin") != f"urn:benchmark:{doc_id}":
        return False
    raw = CORPUS[doc_id][1].encode("utf-8")
    start, end = citation.get("start_byte"), citation.get("end_byte")
    if type(start) is not int or type(end) is not int or not 0 <= start < end <= len(raw):
        return False
    try:
        return raw[start:end].decode("utf-8") == citation.get("text")
    except UnicodeDecodeError:
        return False


def grade(case, answer):
    text = normalize(answer.get("context", ""))
    coverage = answer.get("coverage")
    exact = [anchor for anchor in case.required if normalize(anchor.phrase) in text]
    forbidden = [phrase for phrase in case.forbidden if normalize(phrase) in text]
    citations = answer.get("citations")
    verified = None if citations is None else [citation for citation in citations if valid_citation(citation)]
    bound = None if verified is None else sum(
        any(citation["document_id"] == anchor.document
            and normalize(anchor.phrase) in normalize(citation["text"])
            and normalize(citation["text"]) in text
            for citation in verified)
        for anchor in case.required
    )
    semantic_ok = coverage in case.coverage and len(exact) == len(case.required) and not forbidden
    citation_ok = None if verified is None else (
        len(verified) == len(citations) and bound == len(case.required)
        and (coverage != "none" or not citations)
    )
    return {
        "coverage": coverage,
        "requiredFacts": len(case.required),
        "exactFacts": len(exact),
        "forbiddenFacts": forbidden,
        "citations": None if verified is None else len(citations),
        "validCitations": None if verified is None else len(verified),
        "boundFacts": bound,
        "semanticPass": semantic_ok,
        "citationPass": citation_ok,
        "qualityPass": semantic_ok and (citation_ok is True or (citation_ok is None and not case.required)),
    }


def mcp_answer(response, nonce):
    if response.get("id") != nonce or response.get("error"):
        raise BenchError("MCP reply did not match the tools/call request")
    result = response.get("result", {})
    if result.get("isError"):
        raise BenchError("MCP tools/call returned isError")
    text = "\n".join(item.get("text", "") for item in result.get("content", []) if item.get("type") == "text")
    header, _, context = text.partition("\n---\n")
    fields = dict(MCP_FIELD.findall(header))
    structured = result.get("structuredContent") or {}
    answer = {
        "coverage": structured.get("coverage", fields.get("coverage")),
        "context": structured.get("context", context),
    }
    if isinstance(structured.get("citations"), list):
        answer["citations"] = structured["citations"]
    return answer


def invoke(base, project, transport, case, options):
    root = f"/api/projects/{project}"
    request = {"query": case.query, "size": options.size, "effort": options.effort}
    if transport == "http":
        return fetch(base, root + "/augment", options.timeout, "POST", request)
    nonce = f"bench-{secrets.token_hex(8)}"
    response = fetch(base, root + "/mcp", options.timeout, "POST", {
        "jsonrpc": "2.0", "id": nonce, "method": "tools/call",
        "params": {"name": "augment_context", "arguments": request},
    })
    return mcp_answer(response, nonce)


def trial(base, project, transport, case, options, repeat):
    start = perf_counter()
    try:
        answer = invoke(base, project, transport, case, options)
        elapsed = perf_counter() - start
        quality = grade(case, answer)
    except (BenchError, AttributeError, TypeError, KeyError) as error:
        return {"case": case.name, "repeat": repeat, "seconds": perf_counter() - start, "error": str(error)}
    return {"case": case.name, "repeat": repeat, "seconds": elapsed, **quality}


def model_usage(result):
    usage = (result or {}).get("usage")
    if not isinstance(usage, dict) or not isinstance(usage.get("entries"), list):
        return None
    entries = usage["entries"]
    chat = [entry for entry in entries if entry.get("kind") == "chat"]
    return {
        "modelCalls": sum(entry.get("calls", 0) for entry in entries),
        "chatCalls": sum(entry.get("calls", 0) for entry in chat),
        "chatInputTokens": sum(entry.get("input", 0) for entry in chat),
        "chatOutputTokens": sum(entry.get("output", 0) for entry in chat),
        "chatReasoningTokens": sum(entry.get("reasoning", 0) for entry in chat),
        "chatMeasuredCalls": sum(entry.get("measured", 0) for entry in chat),
        "chatRequestMilliseconds": sum(entry.get("ms", 0) for entry in chat),
    }


def recorded_runs(base, project, transports, warmup, deadline):
    root = f"/api/projects/{project}/runs"
    modes = {"api": "http", "mcp": "mcp"}
    counts = defaultdict(int)
    results = {transport: [] for transport in transports}
    history = []
    while True:
        rows = fetch(base, f"{root}?limit=100&offset={len(history)}", deadline)
        history.extend(rows)
        if len(rows) < 100:
            break
    for row in reversed(history):
        transport = modes.get(row["source"])
        if transport not in results or row["status"] != "ok":
            continue
        if row["query"] == CASES[0].query and counts[transport] < warmup:
            counts[transport] += 1
            continue
        item = fetch(base, f"{root}/{quote(row['id'], safe='')}", deadline)
        usage = model_usage(item["result"])
        if usage is not None:
            results[transport].append(usage)
    return results


def percentiles(values):
    if not values:
        return None
    ordered = sorted(values)
    return {f"p{int(fraction * 100)}": round(ordered[math.ceil(fraction * len(ordered)) - 1], 3)
            for fraction in (0.5, 0.95)}


def summary(samples, wall, usage):
    response_samples = [sample for sample in samples if "error" not in sample]
    passes = [sample for sample in response_samples if sample.get("qualityPass")]
    cited = [sample for sample in response_samples if sample.get("citationPass") is not None]
    total_facts = sum(sample.get("requiredFacts", 0) for sample in response_samples)
    valid_citations = sum(sample.get("validCitations") or 0 for sample in cited)
    emitted_citations = sum(sample.get("citations") or 0 for sample in cited)
    return {
        "attempts": len(samples),
        "responses": len(response_samples),
        "errors": len(samples) - len(response_samples),
        "semanticPasses": sum(sample["semanticPass"] for sample in response_samples),
        "citationAssessable": len(cited),
        "citationPasses": sum(sample["citationPass"] for sample in cited),
        "qualityPasses": len(passes),
        "falseCoverageOk": sum(sample["coverage"] == "ok" and not sample["qualityPass"] for sample in response_samples),
        "exactFactRecallOnResponses": (sum(sample["exactFacts"] for sample in response_samples) / total_facts if total_facts else None),
        "byteExactCitationPrecision": valid_citations / emitted_citations if emitted_citations else None,
        "latencySeconds": percentiles([sample["seconds"] for sample in samples]),
        "qualityPassLatencySeconds": percentiles([sample["seconds"] for sample in passes]),
        "activeSeconds": round(wall, 3),
        "qualityPassesPerSecond": round(len(passes) / wall, 3) if wall else None,
        "usageRuns": len(usage),
        "usageMeans": {
            field: round(sum(run[field] for run in usage) / len(usage), 2)
            for field in usage[0]
        } if usage else None,
    }


def options_for_cli():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--endpoint", action="append", required=True, metavar="NAME=URL")
    parser.add_argument("--allow-production", action="store_true")
    parser.add_argument("--model-url", required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--context-tokens", default=8192, type=int)
    parser.add_argument("--transport", choices=("http", "mcp", "both"), default="both")
    parser.add_argument("--effort", choices=("light", "middle", "high", "xhigh"), default="middle")
    parser.add_argument("--size", choices=("small", "medium", "large"), default="small")
    parser.add_argument("--writer", choices=("template", "llm"), default="template")
    parser.add_argument("--repeats", default=3, type=int)
    parser.add_argument("--concurrency", default=1, type=int)
    parser.add_argument("--warmup", default=1, type=int)
    parser.add_argument("--timeout", default=150, type=float)
    parser.add_argument("--seed", default=20261202, type=int)
    parser.add_argument("--case", action="append", choices=tuple(case.name for case in CASES))
    parser.add_argument("--output", required=True, type=Path)
    options = parser.parse_args()
    try:
        endpoints = [endpoint(value, options.allow_production) for value in options.endpoint]
        check_url(options.model_url, origin_only=False)
    except ValueError as error:
        parser.error(str(error))
    if len(endpoints) < 2 or len({name for name, _ in endpoints}) != len(endpoints):
        parser.error("Supply two or more uniquely named endpoints")
    if (not 1 <= options.repeats <= 30 or not 1 <= options.concurrency <= 16
            or not 0 <= options.warmup <= 5 or not 0 < options.timeout <= 7200
            or not 1024 <= options.context_tokens <= 2000000):
        parser.error("Invalid repeats, concurrency, warmup, context window, or timeout")
    if options.output.exists():
        parser.error("Output already exists")
    return options, endpoints


def main():
    options, endpoints = options_for_cli()
    stamp = secrets.token_hex(5)
    transports = ("http", "mcp") if options.transport == "both" else (options.transport,)
    cases = [case for case in CASES if not options.case or case.name in options.case]
    modes = [(name, base, f"bench-{stamp}-{index}") for index, (name, base) in enumerate(endpoints)]
    for name, base, _ in modes:
        if fetch(base, "/health", 5).get("status") != "ok":
            raise BenchError(f"{base} did not report healthy")
        open_session(name, base)
        fetch(base, "/api/project-catalog", 5)
    for name, base, project in modes:
        print(f"Seeding {name} project {project}", flush=True)
        configure(base, project, options)
    for name, base, project in modes:
        for transport in transports:
            for repeat in range(options.warmup):
                warmed = trial(base, project, transport, CASES[0], options, repeat)
                if "error" in warmed:
                    raise BenchError(f"{name}/{transport} warmup failed: {warmed['error']}")
    samples = defaultdict(list)
    seconds = defaultdict(float)
    order = []
    rng = random.Random(options.seed)
    for repeat in range(options.repeats):
        ordered = cases.copy()
        rng.shuffle(ordered)
        for transport in transports:
            first = repeat % len(modes)
            for name, base, project in modes[first:] + modes[:first]:
                print(f"{name}/{transport} repeat {repeat + 1}/{options.repeats}", flush=True)
                order.append({"endpoint": name, "transport": transport, "repeat": repeat + 1,
                              "cases": [case.name for case in ordered]})
                started = perf_counter()
                with ThreadPoolExecutor(max_workers=options.concurrency) as executor:
                    results = executor.map(lambda case: trial(base, project, transport, case, options, repeat + 1), ordered)
                    samples[name, transport].extend(results)
                seconds[name, transport] += perf_counter() - started
    compiled = {}
    for name, base, project in modes:
        usage_error = None
        try:
            usage = recorded_runs(base, project, transports, options.warmup, 15)
        except BenchError as error:
            usage, usage_error = {}, str(error)
        compiled[name] = {"endpoint": base, "project": project, "usageError": usage_error, "transports": {
            transport: {
                "summary": summary(samples[name, transport], seconds[name, transport], usage.get(transport, [])),
                "samples": samples[name, transport],
            }
            for transport in transports
        }}
    manifest = {
        "model": options.model, "modelUrl": options.model_url, "window": options.context_tokens,
        "effort": options.effort, "size": options.size, "writer": options.writer,
        "repeats": options.repeats, "concurrency": options.concurrency,
        "warmupPerTransport": options.warmup, "seed": options.seed, "corpus": CORPUS,
        "gold": [asdict(case) for case in cases],
    }
    manifest_hash = hashlib.sha256(json.dumps(manifest, ensure_ascii=False, sort_keys=True).encode("utf-8")).hexdigest()
    report = {
        "generatedAt": datetime.now(timezone.utc).isoformat(), "manifestSha256": manifest_hash,
        "manifest": manifest, "executionOrder": order, "endpoints": compiled,
    }
    with options.output.open("x", encoding="utf-8") as output:
        json.dump(report, output, ensure_ascii=False, indent=2)
        output.write("\n")
    print(options.output.resolve())


if __name__ == "__main__":
    try:
        main()
    except BenchError as error:
        raise SystemExit(str(error)) from error
