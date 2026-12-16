"""Exercise the installed MCP project using expectations from this specific edition."""
import argparse
import json
from pathlib import Path
import re
import time
from concurrent.futures import ThreadPoolExecutor

from release import validate
from probe import probe


def evaluate(slug,case):
    start=time.monotonic()
    text,answer=probe(slug,case["query"])
    citations=answer["citations"]
    body="\n".join(c["text"] for c in citations if c["origin"] in case["urls"])
    origins=list(dict.fromkeys(c["origin"] for c in citations))
    def match(s):
        if re.fullmatch(r"\d+개",s):
            return bool(re.search(r"(?<!\d)"+s[:-1]+r"(?:개|(?=,))",body))
        return s.casefold() in body.casefold()
    missing=[s for s in case["terms"] if not match(s)]
    ok=not missing and bool(set(origins)&set(case["urls"])) and all(origins)
    if not case["terms"]:
        ok=not citations and answer["coverage"]=="none"
    return dict(query=case["query"],ok=ok,seconds=round(time.monotonic()-start,1),
                coverage=answer["coverage"],origins=origins,missing=missing,
                titles=[c["title"] for c in citations])


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("folder",type=Path)
    parser.add_argument("--jobs",type=int,default=1,choices=[1,2])
    parser.add_argument("--only",type=int,nargs="+")
    parser.add_argument("--report",type=Path)
    parser.add_argument("--literal",action="store_true")
    args=parser.parse_args()
    slug=validate(args.folder)["project"]
    cases=json.loads((args.folder/"cases.json").read_bytes())
    if args.only:
        cases=[cases[i-1] for i in args.only]
    if args.literal:
        titles=[]
        for c in cases:
            if not c["terms"]:
                continue
            if "max_position_embeddings" in c["query"]:
                titles.append(dict(c,query=c["query"].split()[0].split("/")[-1]+" max_position_embeddings"))
            elif "PyPI" in c["query"]:
                name=c["query"].split("PyPI ")[1].split()[0].removesuffix("의")
                titles.append(dict(c,query=name+" 최신 정식 버전"))
            elif "AI타임스" in c["query"] and "제미나이" in c["query"]:
                titles.append(dict(c,query="맥용 제미나이"))
        cases=titles
    report=args.report or args.folder/"evaluation.json"
    results=[]
    with ThreadPoolExecutor(args.jobs) as pool:
        futures=[pool.submit(evaluate,slug,c) for c in cases]
        for case,f in zip(cases,futures):
            try:
                r=f.result()
            except Exception as exc:
                r=dict(query=case["query"],ok=False,error=type(exc).__name__)
            print(r,flush=True)
            results.append(r)
            record=dict(project=slug,concurrency=args.jobs,mode="full-text" if args.literal else "hybrid",
                        passed=sum(x["ok"] for x in results),count=len(results),results=results)
            report.write_text(json.dumps(record,ensure_ascii=False,indent=2),"utf8")
    if not results or not all(r["ok"] for r in results):
        raise SystemExit(1)


if __name__=="__main__":
    main()
