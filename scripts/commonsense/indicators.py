"""World Bank WDI. Keep each indicator's year and series link."""
from argparse import ArgumentParser
from pathlib import Path
from collect import WB, TODAY, get, save

PLACES = dict(pair.split(":") for pair in """
WLD:세계 KOR:대한민국 PRK:북한 CHN:중국 JPN:일본 USA:미국 CAN:캐나다 MEX:멕시코 BRA:브라질 ARG:아르헨티나 COL:콜롬비아 PER:페루 CHL:칠레
GBR:영국 FRA:프랑스 DEU:독일 ITA:이탈리아 ESP:스페인 NLD:네덜란드 POL:폴란드 CHE:스위스 BEL:벨기에 SWE:스웨덴 NOR:노르웨이 DNK:덴마크 FIN:핀란드 ISL:아이슬란드
PRT:포르투갈 AUT:오스트리아 IRL:아일랜드 HUN:헝가리 CZE:체코 GRC:그리스 RUS:러시아 UKR:우크라이나 TUR:튀르키예
IND:인도 PAK:파키스탄 BGD:방글라데시 NPL:네팔 LKA:스리랑카 MNG:몽골 KAZ:카자흐스탄 UZB:우즈베키스탄
IDN:인도네시아 MYS:말레이시아 THA:태국 VNM:베트남 SGP:싱가포르 PHL:필리핀 MMR:미얀마 KHM:캄보디아 LAO:라오스
AUS:호주 NZL:뉴질랜드 SAU:사우디아라비아 ARE:아랍에미리트 QAT:카타르 ISR:이스라엘 IRN:이란 IRQ:이라크
EGY:이집트 NGA:나이지리아 KEN:케냐 ETH:에티오피아 ZAF:남아프리카공화국 MAR:모로코 GHA:가나 TZA:탄자니아 DZA:알제리
""".split())
SERIES = {
    "SP.POP.TOTL": ("총인구", "명", 0),
    "SP.POP.65UP.TO.ZS": ("65세 이상 인구 비중", "%", 2),
    "SP.URB.TOTL.IN.ZS": ("도시 인구 비중", "%", 2),
    "SP.DYN.LE00.IN": ("출생 시 기대수명", "년", 2),
    "SP.DYN.TFRT.IN": ("합계출산율", "명", 3),
    "NY.GDP.MKTP.CD": ("명목 국내총생산 GDP", "미국 달러", 0),
    "NY.GDP.PCAP.CD": ("1인당 명목 GDP", "미국 달러", 0),
    "NY.GDP.MKTP.KD.ZG": ("실질 GDP 성장률", "%", 2),
    "IT.NET.USER.ZS": ("인터넷 이용 인구 비율", "%", 2),
    "EG.ELC.ACCS.ZS": ("전기 접근 가능 인구 비율", "%", 2),
    "AG.LND.FRST.ZS": ("육지 면적 중 산림 비율", "%", 2),
}


def collect(folder):
    rows = []
    for code, (label, unit, digits) in SERIES.items():
        year = int(TODAY[:4])
        meta, data = get(f"{WB}/country/all/indicator/{code}", format="json",
                         date=f"{year-5}:{year}", per_page=2500, source=2)
        if meta["pages"] != 1 or meta["lastupdated"] > TODAY:
            raise ValueError(meta)
        found = 0
        for iso, country in PLACES.items():
            history = sorted(((item["date"], item["value"]) for item in data if
                              item["countryiso3code"] == iso and item["value"] is not None),
                             reverse=True)[:3]
            if not history:
                continue
            values = ", ".join(f"{y}년 {v:,.{digits}f}{unit}" for y, v in history)
            title = f"{country} {label}"
            rows.append(dict(title=title, text=f"{title}({iso}) · {values}. 관측 연도별 세계은행 WDI 수치로 실시간 값과 다를 수 있다.",
                             url=f"https://data.worldbank.org/indicator/{code}?locations={iso if iso=='WLD' else next(x['country']['id'] for x in data if x['countryiso3code']==iso)}",
                             credit=f"World Bank · World Development Indicators · {code} · {meta['lastupdated']} 갱신 · 단위 번역 및 반올림 · CC BY 4.0 https://creativecommons.org/licenses/by/4.0/",
                             asof=TODAY))
            found += 1
        if found < len(PLACES) // 2:
            raise ValueError(code)
        print(code, found, flush=True)
    save(folder, "wdi", rows)


if __name__ == "__main__":
    parser = ArgumentParser()
    parser.add_argument("folder", type=Path)
    collect(parser.parse_args().folder)
