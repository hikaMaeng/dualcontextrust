"""Connected staging only. Only keep KOGL type 1 article text; no media."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import date
import json
from pathlib import Path
import re
import time

from lxml import html
import requests

BASE = "https://www.korea.kr/news/"
SKIP = re.compile(r"국방부|방위사업청|방사청|병무청|무기체계|총기|미사일|사격|전투기|군사훈련|백신제조|바이러스배양|악성코드|해킹기법|KTV|기자단|사진뉴스")


def read(url):
    for attempt in range(4):
        time.sleep(.6)
        try:
            r = requests.get(url, headers={"User-Agent": "DualContextOffline/1.1 (KOGL reference archive)"}, timeout=20)
            if r.status_code == 429:
                time.sleep(max(25, int(r.headers.get("Retry-After", "25"))))
                continue
            r.raise_for_status()
            return html.fromstring(r.content.decode("utf8"))
        except (requests.RequestException, UnicodeError):
            time.sleep(2**attempt)
    raise RuntimeError(url)


def clean(s):
    return " ".join(s.split())


def article(uid, day, folder):
    path = folder / (uid + ".json")
    if path.exists():
        return "cached"
    url = BASE + "policyNewsView.do?newsId=" + uid
    dom = read(url)
    if not dom.xpath('//div[@class="kogl"]//img[contains(@alt,"1유형") and contains(@src,"open_type_01")]'):
        return "license"
    head = dom.xpath('//div[@class="article_head"]//div[@class="info"]')[0]
    publisher = clean(" ".join(head.xpath('./span[2]//text()[not(parent::i)]')))
    title = clean(dom.xpath('string(//meta[@property="og:title"]/@content)'))
    published = clean(head.xpath('string(./span[1])')).replace(".", "-")
    if published != day or not title or not publisher or SKIP.search(title + publisher):
        return "metadata"
    paras = []
    for p in dom.xpath('//div[@class="view_cont"]/p'):
        if p.xpath('.//img|.//iframe|.//video'):
            continue
        text = clean(p.text_content())
        if text.startswith(("문의", "자료 출처", "☞", "▶ 자세한", "※ 문의")):
            continue
        if not text or re.search(r"무단전재|재배포 금지|기자\s*=|사진\s*=|사진\s*제공|연합뉴스|ⓒ|저작권자|@|0\d{1,2}-\d{3,4}-\d{4}", text):
            continue
        if text not in paras:
            paras.append(text)
    if sum(map(len, paras)) < 410:
        return "short"
    row = dict(day=published, title=title, publisher=publisher, url=url, paragraphs=paras)
    with path.open("x", encoding="utf8") as f:
        json.dump(row, f, ensure_ascii=False)
    return "saved"


def crawl(folder, start, end):
    folder.mkdir(exist_ok=True, parents=True)
    seen, results = set(), {}
    failures = []
    with ThreadPoolExecutor(2) as pool:
        for number in range(1, 180):
            page = read(BASE + "policyNewsList.do?pageIndex=" + str(number))
            entries = page.xpath('//a[contains(@href,"policyNewsView.do?newsId=") and .//span[@class="lead"]]')
            if not entries:
                raise ValueError("No articles found")
            dates, pending = [], []
            for a in entries:
                uid = re.search(r"newsId=(\d+)", a.get("href"))[1]
                day = clean(a.xpath('string(.//span[@class="source"]/span[1])')).replace(".", "-")
                date.fromisoformat(day)
                dates.append(day)
                if not start <= day <= end or uid in seen or SKIP.search(
                        a.xpath('string(.//strong)') + a.xpath('string(.//span[@class="source"])')):
                    continue
                seen.add(uid)
                pending.append((uid, pool.submit(article, uid, day, folder)))
            for uid, job in pending:
                try:
                    reason = job.result()
                except Exception as exc:
                    failures.append((uid, str(exc)))
                    reason = "error"
                results[reason] = results.get(reason, 0) + 1
            print(number, min(dates), results, flush=True)
            if min(dates) < start:
                break
    if failures:
        raise RuntimeError(failures)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--start", required=True)
    parser.add_argument("--end", required=True)
    args = parser.parse_args()
    crawl(args.folder, args.start, args.end)
