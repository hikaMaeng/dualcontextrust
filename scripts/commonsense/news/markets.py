"""ECB reference cross rates and EIA observations. Preserve missing trading days."""
from collections import defaultdict
from datetime import datetime, timedelta
from decimal import Decimal, ROUND_HALF_UP
from pathlib import Path
from statistics import mean
import re
import sys
import xml.etree.ElementTree as ET

from lxml import html
import requests
from edition import CUTOFF, write

ECB = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-hist-90d.xml"
EIA = "https://www.eia.gov/dnav/pet/hist/"
START = "2026-10-01"


def download(url):
    resp = requests.get(url, timeout=40)
    resp.raise_for_status()
    return resp.content


def fx(start=START, cutoff=CUTOFF):
    data = {}
    for node in ET.fromstring(download(ECB)).iter():
        day = node.get("time")
        if not day or not start <= day <= cutoff:
            continue
        rates = {e.get("currency"): Decimal(e.get("rate")) for e in node}
        data[day] = {k:rates[k] for k in ["KRW","JPY","CNY","USD"]}
    return {d: data[d] for d in sorted(data)}


def oil(code, start=START, cutoff=CUTOFF):
    data = {}
    root = html.fromstring(download(EIA+code+".htm"))
    for tr in root.xpath('//tr[td[@class="B6"]]'):
        cells = [" ".join(td.text_content().split()) for td in tr.xpath("./td")]
        if len(cells) != 6 or not re.match(r"^\d{4} ", cells[0]):
            continue
        if not int(start[:4])-1 <= int(cells[0][:4]) <= int(cutoff[:4]):
            continue
        monday = datetime.strptime(cells[0].split(" to ")[0].replace("- ","-"), "%Y %b-%d").date()
        assert monday.weekday() == 0
        for i, value in enumerate(cells[1:]):
            day = (monday+timedelta(days=i)).isoformat()
            if start <= day <= cutoff and re.fullmatch(r"\d+[.]\d+",value):
                data[day] = Decimal(value)
    return data


def num(x):
    return f"{x.quantize(Decimal('.01'),rounding=ROUND_HALF_UP):,}"


def dated(d):
    return f"{d[:4]}년 {int(d[5:7])}월 {int(d[8:])}일"


def observations(start=START, cutoff=CUTOFF, partial=False):
    rates, brent, wti = fx(start,cutoff), oil("rbrted",start,cutoff), oil("rwtcd",start,cutoff)
    if not partial and min(len(rates),len(brent),len(wti)) < 40:
        raise ValueError("Too few observations")
    series = [
        ("미 달러 1달러당 원화 환율", "원", {d:r["KRW"]/r["USD"] for d,r in rates.items()},
         ECB, "유럽중앙은행(ECB) · 유로 기준환율에서 교차 계산 · 은행 매매가와 다름"),
        ("일본 엔화 100엔당 원화 환율", "원", {d:100*r["KRW"]/r["JPY"] for d,r in rates.items()},
         ECB, "유럽중앙은행(ECB) · 유로 기준환율에서 교차 계산 · 100엔 기준"),
        ("중국 위안화 1위안당 원화 환율", "원", {d:r["KRW"]/r["CNY"] for d,r in rates.items()},
         ECB, "유럽중앙은행(ECB) · 유로 기준환율에서 교차 계산"),
        ("유로 1유로당 원화 기준환율", "원", {d:r["KRW"] for d,r in rates.items()},
         ECB, "유럽중앙은행(ECB) · 기준환율 반올림"),
        ("브렌트유 유럽 현물 배럴당 가격", "달러", brent, EIA+"rbrted.htm", "미국 에너지정보청 EIA · 일별 현물"),
        ("WTI 서부텍사스산 원유 쿠싱 현물 배럴당 가격", "달러", wti, EIA+"rwtcd.htm", "미국 에너지정보청 EIA · 일별 현물"),
    ]
    for name, unit, prices, url, credit in series:
        by_month = defaultdict(dict)
        for day in sorted(prices):
            by_month[day[:7]][day] = prices[day]
        summaries = []
        for m, values in by_month.items():
            low, high = min(values,key=values.get), max(values,key=values.get)
            first,last = min(values),max(values)
            summary = (f"{dated(first)}~{dated(last)} 관측 {len(values)}일의 평균은 {num(mean(values.values()))}{unit}, "
                       f"최저는 {low} {num(values[low])}{unit}, 최고는 {high} {num(values[high])}{unit}이다.")
            summaries.append(summary)
            observations = " / ".join(f"{int(d[8:])}일 {num(v)}" for d,v in values.items())
            label = f"{m[:4]}년 {int(m[5:])}월 {name}"
            yield dict(day=last, asof=cutoff, title=label, url=url, credit=credit,
                       text=f"{label}({unit}) · {summary} 미발표일은 제외했다. 일별 값({unit})은 {observations}.")
        if partial:
            continue
        last = max(prices)
        yield dict(title=f"{name} 10~12월 비교", day=last, asof=CUTOFF, url=url, credit=credit,
                   text=f"{name} · 마지막 관측일 {dated(last)}의 값은 {num(prices[last])}{unit}이다. "
                        + " ".join(summaries) + " 12월은 일부 기간이며 전체 월평균과 구별한다.")


if __name__ == "__main__":
    write(Path(sys.argv[1]),"prices",list(observations()))
