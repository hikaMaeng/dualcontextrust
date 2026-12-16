"""Dated international event abstracts, linked to coverage and the original chronicle."""
from collections import Counter
from datetime import date, timedelta
from pathlib import Path
import re
import sys
from urllib.parse import urlparse

from lxml import html
from edition import CUTOFF, write
from collect import get

CATEGORIES = {"Business and economy":"기업과 경제", "Science and technology":"과학과 기술",
              "Arts and culture":"문화와 예술", "Sports":"스포츠", "Health and environment":"건강과 환경",
              "International relations":"국제 관계", "Politics and elections":"정치와 선거"}
EXCLUDE = re.compile(r"\b(kill\w*|murder\w*|arm(?:ed|y)|gun\w*|weapons?|military|attack\w*|war|missiles?|bomb\w*|terror\w*|violence|soldiers?|strikes?|nuclear|airstrikes?|virus\w*|pathogen\w*|vaccine\w*|outbreaks?|malware|exploits?|vulnerabilit\w*)\b",re.I)
NAMES = {
    "United States":"미국", "China":"중국", "Chinese":"중국", "Japan":"일본", "South Korea":"한국", "European Union":"유럽연합",
    "Germany":"독일", "India":"인도", "France":"프랑스", "Australia":"호주", "Brazil":"브라질", "United Kingdom":"영국",
    "Canada":"캐나다", "Samsung":"삼성전자", "Modexus":"모덱서스", "Ford":"포드", "NASA":"미 항공우주국",
    "Roman Space Telescope":"로먼 우주망원경", "oil":"원유", "gasoline":"휘발유", "recall":"리콜",
    "rare earth":"희토류", "semiconductor":"반도체", "Microsoft":"마이크로소프트", "Google":"구글", "Apple":"애플",
    "Nvidia":"엔비디아", "central bank":"중앙은행", "interest rate":"금리", "inflation":"물가", "acquire":"인수",
    "tariff":"관세", "trade":"무역", "agreement":"협정", "election":"선거", "climate":"기후", "world cup":"월드컵",
    "spacecraft":"우주선", "Euro banknote":"유로 지폐", "Malawi":"말라위", "Kenya":"케냐", "Bangladesh":"방글라데시",
    "Indonesia":"인도네시아","European Central Bank":"유럽중앙은행","electric vehicle":"전기차","automaker":"자동차",
}


def events(start="2026-10-01", cutoff=CUTOFF):
    seen = set()
    day0, day1 = date.fromisoformat(start), date.fromisoformat(cutoff)
    months = "January February March April May June July August September October November December".split()
    cursor = day1
    while cursor >= day0:
        page = f"Portal:Current events/{months[cursor.month-1]} {cursor.year}"
        cursor = cursor.replace(day=1) - timedelta(days=1)
        parsed = get("https://en.wikipedia.org/w/api.php", action="parse", page=page,
                     prop="text|revid", format="json")["parse"]
        root = html.fromstring(parsed["text"]["*"])
        for block in root.xpath('//div[contains(@class,"current-events-main")]'):
            day = block.xpath('string(.//span[contains(@class,"dtstart")])')
            if not day or not start <= day <= cutoff:
                continue
            date.fromisoformat(day)
            for category in block.xpath('./div[contains(@class,"current-events-content")]/p'):
                topic = CATEGORIES.get(category.text_content().strip())
                if not topic:
                    continue
                for li in category.xpath('following-sibling::ul[1]//li[a[contains(@class,"external")]]'):
                    refs = [a.get("href") for a in li.xpath('./a[contains(@class,"external")]')
                            if a.get("href","").startswith("https://")]
                    if not refs or li.xpath(".//ul"):
                        continue
                    for link in li.xpath('./a[contains(@class,"external")]'):
                        link.drop_tree()
                    body = " ".join(li.text_content().split())
                    if not 70 <= len(body) <= 850 or EXCLUDE.search(body) or body in seen:
                        continue
                    if topic == "국제 관계" and not re.search("trade|tariff|investment|climate|summit|agreement|treaty|visas?",body,re.I):
                        continue
                    if topic == "정치와 선거" and not re.search("elect|referendum|resign|inaugurat",body,re.I):
                        continue
                    seen.add(body)
                    names = [k for k in NAMES if re.search(r"\b"+re.escape(k)+r"\b",body,re.I)]
                    aliases = list(dict.fromkeys([NAMES[k] for k in names]))
                    source = urlparse(refs[0]).hostname
                    title = f"{day} {topic} · {' '.join(aliases)} · {source}"
                    yield dict(title=title, day=day, asof=cutoff, aliases=names+aliases,
                               text=f"{title} (국제 동향 연표의 사건일, 영문 요약)\n{body}",
                               url=f"https://en.wikipedia.org/w/index.php?oldid={parsed['revid']}#{block.get('id')}",
                               reports=refs,
                               credit=f"Wikipedia contributors · Portal:Current events · 발췌 및 색인어 추가 · CC BY-SA 4.0 https://creativecommons.org/licenses/by-sa/4.0/ · 보도 링크 {refs[0]}")


def save_groups(folder, rows, partial=False):
    groups = {"business": ("기업과 경제",), "politics": ("정치와 선거", "국제 관계"),
              "sports": ("스포츠", "문화와 예술"), "science": ("과학과 기술", "건강과 환경")}
    for key, names in groups.items():
        selected = [r for r in rows if r["title"].split(" · ")[0][11:] in names]
        if selected or not partial:
            write(folder, key, selected)


if __name__ == "__main__":
    rows = sorted(events(),key=lambda r:r["day"],reverse=True)
    print(Counter(r["day"][:7] for r in rows))
    if len(rows) < 100:
        raise ValueError("Check month pages")
    save_groups(Path(sys.argv[1]), rows)
