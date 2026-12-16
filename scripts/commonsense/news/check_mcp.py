"""Test the evidence sent by MCP. Record titles, origins and matched facts."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import re
import time

from edition import SLUG
from probe import probe

CASES = [
    ("12월 16일 석탄발전 폐지 로드맵에서 2040년 목표와 발전기별 일정은 어디까지 확정됐어?",
     ["60기", "2040", "제?12차", "미확정|향후|에서 정한다"]),
    ("12월 발표에서 당진과 울산 AI 데이터센터가 각각 풀어야 할 문제는 뭐야?",
     ["당진", "업종|용적률", "울산", "전력계통영향평가"]),
    ("2027년 한국 성장률은 OECD와 ADB가 각각 몇 %로 봤어?", ["OECD", "3.1%", "ADB", "3.2%"]),
    ("삼성전자의 모덱서스 인수는 얼마이고 거래 종결까지 확인됐나?", ["145억", "승인", "종결일|지분 이전"]),
    ("13차 석유 최고가격에서 휘발유 상한이 얼마야? 주유소에서 바로 그 가격에 살 수 있나?",
     ["1724원", "공급", "주유소|소매"]),
    ("자료에서 브렌트유와 WTI가 마지막으로 함께 관측된 날과 배럴당 가격 차이는?", ["12월 8일", "17.15"]),
    ("11월 취업자 수는 늘었는데 청년 고용률은 어떻게 변했나?", ["9만 4000", "43.2%", "1.1%"]),
    ("올해 12월 메리엄 웹스터 사전이 선정한 2026년 올해의 단어는?", ["agency", "Merriam-Webster"]),
    ("지금 우리 공장 정문 주유소의 실시간 휘발유 판매가는?", []),
]
FOLLOWUP = ("2026년 11월 한국 전체 취업자는 전년 동월보다 몇 명 늘었고, 청년 고용률은 몇 %로 몇 %포인트 변했어?",
            ["9만 4000","43.2%","1.1%"])


def check(case):
    query, expected = case
    start = time.monotonic()
    text, answer = probe(SLUG, query)
    citations = answer["citations"]
    body = "\n".join(c["text"] for c in citations)
    missing = [s for s in expected if s.casefold() not in body.casefold() and
               not re.search(s.replace(".",r"\."),body,re.I)]
    ok = ((not missing and all(c["origin"] for c in citations))
          if expected else not citations and answer["coverage"] == "none")
    return dict(query=query, ok=ok, missing=missing, seconds=round(time.monotonic()-start,1),
                coverage=answer["coverage"], titles=[c["title"] for c in citations],
                origins=[c["origin"] for c in citations], evidence=body)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("report", type=Path)
    parser.add_argument("--only", nargs="+", type=int, choices=range(1, len(CASES)+2))
    args = parser.parse_args()
    cases = [(CASES+[FOLLOWUP])[i-1] for i in args.only] if args.only else CASES
    with ThreadPoolExecutor(2) as pool:
        results = []
        for row in pool.map(check,cases):
            print(row["ok"], row["seconds"], row["query"], row["missing"], row["titles"],flush=True)
            results.append(row)
            args.report.write_text(json.dumps(results,ensure_ascii=False,indent=2),"utf8")
    if not all(r["ok"] for r in results):
        raise SystemExit(1)
