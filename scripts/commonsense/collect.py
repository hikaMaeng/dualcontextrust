"""Collect public reference material on a connected staging machine."""
import argparse
from datetime import date
import json
from pathlib import Path
import re
import time

ROOT = Path(__file__).resolve().parent
TODAY = date.today().isoformat()
WIKI = "https://ko.wikipedia.org/w/api.php"
WB = "https://api.worldbank.org/v2"


def get(url, **params):
    import requests

    for i in range(4):
        try:
            response = requests.get(url, params=params, timeout=40,
                headers={"User-Agent": "DualContextOffline/1.0 (Korean educational reference; local snapshot)"})
            response.raise_for_status()
            data = response.json()
            if isinstance(data, dict) and "error" in data:
                raise ValueError(data["error"])
            return data
        except (ValueError, requests.RequestException):
            if i == 3:
                raise
            time.sleep(20 * 2**i)


def topics():
    for line in (ROOT / "topics.txt").read_text("utf8").splitlines():
        if line and not line.startswith("#"):
            key, name, words, titles = line.split("|")
            yield key, name, words.replace(" ", "|").replace("_", " ").split("|"), [
                t.replace("_", " ") for t in titles.split()]


def save(folder, key, rows):
    if not rows:
        raise ValueError(key)
    data = "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows)
    dest = folder / (key + ".jsonl")
    with dest.open("x", encoding="utf8", newline="\n") as f:
        f.write(data)
    print(key, len(rows), flush=True)


def excerpt(page):
    if (page.get("ns") != 0 or "missing" in page or page.get("title") == "바이오리듬" or
            "disambiguation" in page.get("pageprops", {})):
        return ""
    body = re.sub(r"\s+", " ", page.get("extract", "")).strip()
    body = re.sub(r"\[\d+\]", "", body)
    if re.search(r"동음이의|다음과 같은 뜻|다음 뜻|다음과 같은 의미|displaystyle|\\begin|문서에는|위키백과:|출처 필요", body):
        return ""
    # Keep complete sentences, avoiding dangling formulas or partial paragraphs.
    ends = [m.end() for m in re.finditer(r"[.!?](?=\s|$)", body[:720])]
    if not ends or ends[-1] < 45:
        return ""
    return body[:ends[-1]]


def wiki(folder):
    seen = set()
    for key, _, _, titles in topics():
        path = folder / (key + ".jsonl")
        if path.exists():
            seen.update(json.loads(line)["url"] for line in path.read_text("utf8").splitlines())
            continue
        rows = []
        for i in range(0, len(titles), 18):
            data = get(WIKI, action="query", prop="extracts|info|pageprops",
                       exintro=1, explaintext=1, exlimit=20, exchars=850,
                       redirects=1, titles="|".join(titles[i:i+18]),
                       format="json", formatversion=2, maxlag=5)
            for p in data["query"]["pages"]:
                body = excerpt(p)
                if not body:
                    continue
                url = f"https://ko.wikipedia.org/w/index.php?oldid={p['lastrevid']}"
                if url in seen:
                    continue
                seen.add(url)
                title = p["title"]
                rows.append(dict(title=title, text=body, url=url, asof=TODAY,
                                 credit="한국어 위키백과 기여자 · 도입부 발췌·정리 · CC BY-SA 4.0 https://creativecommons.org/licenses/by-sa/4.0/"))
            time.sleep(4)
        save(folder, key, sorted(rows, key=lambda row: row["title"]))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("folder", type=Path)
    args = ap.parse_args()
    args.folder.mkdir(exist_ok=True, parents=True)
    wiki(args.folder)
