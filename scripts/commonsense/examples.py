"""Package reviewed examples separately from changing statistical series."""
import argparse
from pathlib import Path
from collect import ROOT, save


def examples(folder):
    rows = []
    for line in (ROOT / "current.tsv").read_text("utf8").splitlines():
        title, text, agency, url = line.split("\t")
        rows.append(dict(title=title, text=text, url=url, asof="2026-12-15",
                         credit=agency + " · 발표 요약 · 이후 변경 여부 미확인"))
    save(folder, "current", rows)
    rows = []
    for n, line in enumerate((ROOT / "practice.tsv").read_text("utf8").splitlines(), 1):
        title, text = line.split("\t")
        rows.append(dict(title=title, text=text, url=f"urn:dualcontext:commonsense-ko:20261215:example:{n}",
                         asof="2026-12-15", credit="DualContext · 자체 작성 예시"))
    save(folder, "practice", rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    examples(parser.parse_args().folder)
