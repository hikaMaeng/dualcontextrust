"""Inspect, verify or pack the specific edition. No credentials or private logs."""
import argparse
from collections import Counter
from datetime import date
from hashlib import sha256
import json
from pathlib import Path
import re
from urllib.parse import urlparse
from zipfile import ZipFile, ZIP_DEFLATED

from edition import CATALOG, EXTRAS, CUTOFF, SLUG, ROOT


def inventory(base):
    files = {}
    domestic = {}
    events, links, summaries = set(), set(), set()
    observations = Counter()
    texts = set()
    for key, (name,_,license_name) in CATALOG.items():
        filename = "data/" + key + ".jsonl"
        raw = (base/filename).read_bytes()
        rows = [json.loads(line) for line in raw.splitlines()]
        for r in rows:
            assert all(r.get(k) for k in ["day","title","text","credit","url"])
            assert r["asof"] == CUTOFF and "2026-10-01" <= date.fromisoformat(r["day"]).isoformat() <= CUTOFF
            assert r["text"] not in texts
            texts.add(r["text"])
            for link in [r["url"]] + r.get("related",[]) + r.get("reports",[]):
                assert link.startswith("https://") and urlparse(link).hostname
            if key not in EXTRAS:
                assert "공공누리 제1유형" in r["credit"]
                assert not re.search(r"@|0\d{1,2}-\d{3,4}-\d{4}",r["text"])
                domestic[r["url"]] = r["day"]
            elif key == "prices":
                if "비교" not in r["title"]:
                    n = int(re.search(r"관측 (\d+)일",r["text"])[1])
                    assert n == len(r["text"].split("일별 값")[-1].split(" / "))
                    observations["oil" if "eia.gov" in r["url"] else "fx"] += n
            elif key == "brief":
                summaries.add(r["title"])
            else:
                assert "CC BY-SA 4.0" in r["credit"] and "oldid=" in r["url"]
                events.add(r["text"])
                links.update(r["reports"])
        days = [r["day"] for r in rows]
        files[filename] = dict(name=name, license=license_name, rows=len(rows),
                              start=min(days), end=max(days), sha256=sha256(raw).hexdigest())
    plan = (base/"graph.json").read_bytes()
    assert json.loads(plan)["plan"]["project"] == SLUG
    assert set((base/"data").glob("*.jsonl")) == {base/path for path in files}
    facts = dict(domestic_articles=len(domestic), by_month=dict(Counter(d[:7] for d in domestic.values())),
                 international_events=len(events), linked_reports=len(links),
                 linked_hosts=len({urlparse(link).hostname for link in links}), briefs=len(summaries),
                 observations=dict(observations), total_rows=len(texts))
    assert (len(domestic), len(events), len(summaries),sum(observations.values()), len(texts)) == (574,366,28,313,2199)
    return dict(project=SLUG, asof=CUTOFF, counts=facts, datasets=files, graph_sha256=sha256(plan).hexdigest())


def package(base, manifest):
    (base / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2), "utf8")
    root = ROOT.parents[2]
    files = [ROOT / name for name in ("fetch.py","edition.py","markets.py","briefs.py","international.py",
                                       "pack.py","updates.py","check_mcp.py","select.txt","README.md")]
    files.extend(ROOT.parent / name for name in ("collect.py","install.py","probe.py"))
    files.append(root / "examples/news_graph.rs")
    with ZipFile(base / "commonsense-news-20261216.zip", "w", ZIP_DEFLATED) as z:
        for name in [*manifest["datasets"],"graph.json","manifest.json","evaluation.json"]:
            z.write(base/name, name)
        for path in files:
            z.write(path,path.relative_to(root).as_posix())
        z.write(ROOT / "README.md", "README.md")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Do not disable validation with -O")
    parser = argparse.ArgumentParser()
    parser.add_argument("folder",type=Path)
    parser.add_argument("action",choices=["pack","verify","inspect"])
    args = parser.parse_args()
    manifest = inventory(args.folder)
    if args.action == "pack":
        package(args.folder,manifest)
    elif args.action == "verify":
        if manifest != json.loads((args.folder/"manifest.json").read_bytes()):
            raise ValueError("Unexpected file digest or metadata")
    print(manifest["counts"])
