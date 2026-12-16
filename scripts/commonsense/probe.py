"""Check actual MCP responses on the local server, without exposing the bearer token."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re

import requests

CASES = [
    ("광합성은 빛에너지를 어떤 에너지로 바꾸나?", "화학"),
    ("훈민정음이 반포된 해는 언제야?", "1446"),
    ("물방울이 차가운 컵 바깥에 맺히는 이유는?", "이슬점|결로|수증기"),
    ("2026년 한국 최저임금은 시간당 얼마야?", "10,?320"),
    ("세계은행에 따르면 2025년 대한민국 총인구는 몇 명이야?", "51,?684,?564"),
    ("불량률이 4%에서 3%로 내려가면 몇 퍼센트포인트 줄었어?", "1%포인트"),
    ("2027년 한국 설 연휴는 언제부터 언제까지야?", "2월 6일"),
    ("평균과 중앙값은 극단값에 어떻게 다르게 반응해?", "중앙값"),
    ("삼권분립은 왜 필요해?", "견제|독단|분산"),
    ("2026년 세계 인터넷 이용자는 몇 명이야?", "63억"),
    ("2026년 11월 한국은행 기준금리 결정은?", "3.25"),
    ("오늘 오후 3시 우리 공장 정문 앞 실시간 기온은?", None),
]
LITERAL = [("광합성", "화학"), ("훈민정음", "세종"), ("최저임금 2027년", "10,?700"),
           ("대한민국 총인구", "51,?684,?564"), ("불량률 수율", "양품")]


def token():
    if os.environ.get("DC_HTTP_API_KEY"):
        return os.environ["DC_HTTP_API_KEY"]
    folder = Path(__file__).resolve().parent
    if folder.name != "commonsense" or folder.parent.name != "scripts":
        raise RuntimeError("Set DC_HTTP_API_KEY for the local DualContext deployment")
    env = (folder.parent.parent / ".env").read_text("utf-8-sig")
    return next(line.partition("=")[2].strip().strip("'\"") for line in env.splitlines()
                if line.startswith("DC_HTTP_API_KEY="))


def probe(project, query):
    url = f"http://127.0.0.1:18083/api/projects/{project}/mcp"
    response = requests.post(url, headers={"Authorization": "Bearer " + token()},
        json={"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "augment_context", "arguments": {"query": query, "effort": "light"}}},
        timeout=620, allow_redirects=False)
    response.raise_for_status()
    result = response.json()["result"]
    text = result["content"][0]["text"]
    if result.get("isError"):
        raise RuntimeError(text)
    return text, result["structuredContent"]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--project", default="commonsense-ko")
    parser.add_argument("--literal", action="store_true")
    parser.add_argument("--query")
    parser.add_argument("--report", type=Path)
    parser.add_argument("--jobs", type=int, default=1, choices=range(1, 5))
    args = parser.parse_args()
    if args.query:
        print(probe(args.project, args.query)[0])
        return
    results = []
    cases = LITERAL if args.literal else CASES
    with ThreadPoolExecutor(args.jobs) as pool:
        futures = [pool.submit(probe, args.project, q) for q, _ in cases]
        for (query, pattern), future in zip(cases, futures):
            try:
                text, answer = future.result()
                result = evaluate(query, pattern, text, answer)
            except (RuntimeError, requests.RequestException) as exc:
                result = dict(query=query, ok=False, header=str(exc), sources=[], origins=[])
            results.append(result)
            print("OK" if result["ok"] else "MISS", query, result["header"], result["sources"], flush=True)
            if args.report:
                args.report.write_text(json.dumps(results, ensure_ascii=False, indent=2), "utf8")
    if not all(r["ok"] for r in results):
        raise SystemExit(1)


def evaluate(query, pattern, text, answer):
    sources = answer["citations"]
    ok = ((any(re.search(pattern, c["text"]) for c in sources) and all(c["origin"] for c in sources))
          if pattern else not sources and answer["coverage"] == "none")
    return dict(query=query, ok=ok, header=text.splitlines()[0],
                sources=[c["title"] for c in sources], origins=[c["origin"] for c in sources])


if __name__ == "__main__":
    main()
