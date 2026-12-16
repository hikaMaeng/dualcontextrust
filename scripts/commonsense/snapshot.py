"""Check source records and compare their counts and digests with the offline manifest."""
import argparse
import hashlib
import json
from datetime import date
from pathlib import Path
import re

from collect import topics
from install import EXTRA


def manifest(folder):
    keys = {key for key, *_ in topics()} | set(EXTRA)
    if {p.stem for p in folder.glob("*.jsonl")} != keys:
        raise ValueError("Missing or unexpected datasets")
    result = {}
    origins = set()
    for key in sorted(keys):
        raw = (folder / (key + ".jsonl")).read_bytes()
        lines = raw.decode("utf8").splitlines()
        if not lines:
            raise ValueError(f"Empty dataset {key}")
        for line in lines:
            row = json.loads(line)
            if not all(isinstance(row[k], str) and row[k].strip() and "\0" not in row[k]
                       for k in ("title", "text", "url", "credit", "asof")):
                raise ValueError(key)
            date.fromisoformat(row["asof"])
            link = row["url"]
            if key not in EXTRA and not re.fullmatch(r"https://ko\.wikipedia\.org/w/index\.php\?oldid=\d+", link):
                raise ValueError(link)
            if key == "wdi" and not link.startswith("https://data.worldbank.org/indicator/"):
                raise ValueError(link)
            if key == "current" and not link.startswith("https://"):
                raise ValueError(link)
            if key == "practice" and not link.startswith("urn:dualcontext:commonsense-ko:"):
                raise ValueError(link)
            if link in origins:
                raise ValueError(f"Duplicate source {link}")
            origins.add(link)
        result[key] = {"rows": len(lines), "sha256": hashlib.sha256(raw).hexdigest()}
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    expected = args.folder.parent / "manifest.json"
    actual = manifest(args.folder)
    if args.write:
        with expected.open("x", encoding="utf8") as handle:
            json.dump(actual, handle, indent=2)
    elif actual != json.loads(expected.read_text("utf8")):
        raise ValueError("Snapshot does not match manifest")
    print(len(actual), "datasets,", sum(r["rows"] for r in actual.values()), "records")


if __name__ == "__main__":
    main()
