"""Collect new reports on the connected side. Leave deployment to a reviewed edition."""
import argparse
from datetime import date
from hashlib import sha256
import json
from pathlib import Path

from edition import domestic, write
from fetch import crawl
from international import events, save_groups
from markets import observations


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--start",required=True,type=date.fromisoformat)
    parser.add_argument("--end",required=True,type=date.fromisoformat)
    args = parser.parse_args()
    if not (args.start <= args.end <= date.today()) or (args.end-args.start).days >= 31:
        raise ValueError("Choose 1 to 31 days, ending today or earlier")
    start, end = str(args.start), str(args.end)
    base = args.folder
    base.mkdir(parents=True,exist_ok=False)
    out = base / "candidates"
    out.mkdir()
    crawl(base/"archive", start,end)
    domestic(base/"archive",out,None,start,end)
    results = sorted(events(start,end),key=lambda r:r["day"],reverse=True)
    save_groups(out,results,partial=True)
    prices = list(observations(start,end,partial=True))
    if prices:
        write(out,"prices",prices)
    inventory = dict(start=start,end=end,review_required=True,files={},
                     last_observation={k:max((r["day"] for r in prices if k in r["url"]),default=None)
                                       for k in ("ecb.europa.eu","rbrted","rwtcd")})
    for path in sorted(out.glob("*.jsonl")):
        raw = path.read_bytes()
        rows = [json.loads(line) for line in raw.splitlines()]
        if not all(start <= r["day"] <= end and r["asof"] == end for r in rows):
            raise ValueError(path)
        inventory["files"][path.name] = dict(rows=len(rows),sha256=sha256(raw).hexdigest())
    (base/"review.json").write_text(json.dumps(inventory,indent=2),"utf8")
    print(inventory["last_observation"])


if __name__ == "__main__":
    main()
