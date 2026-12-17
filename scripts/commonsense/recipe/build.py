"""Turn a dated collection into a self-contained DualContext project."""
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile
import argparse
import json
import re
import shutil
import sys
import time

from release import HERE, digest, encode, graph, rows, slug_check, validate, apply

PARENT=HERE.parent
sys.path.insert(0,str(PARENT/"news"))
import briefs, changes, collect, edition, fetch, indicators, international, markets, technology

GROUPS={"기초 지식":2,"국내 동향":2,"해외 사건":1,"경제 통계":2,"비교와 적용":1,"기술 뉴스":2,"기술 사양과 연구":2}
TECH={
    "model":("공개 모델 구조와 사양","모델 설정 사양 컨텍스트 문맥길이 전문가 토큰당 레이어 MoE 텍스트설정 은닉차원 KV헤드 라이선스 max_position_embeddings 파라미터","Hugging Face 모델 설정 메타데이터"),
    "pypi":("Python 패키지와 호환 조건","파이썬 Python PyPI 패키지 휠 wheel 의존성 지원버전 정식판 릴리스 버전 pip 라이브러리","PyPI 배포 메타데이터"),
    "paper":("AI 연구와 논문","논문 학회 연구 아카이브 arxiv 프리프린트 벤치마크","arXiv 및 Daily Papers 서지 정보와 일부 짧은 인용"),
    "cloud":("클라우드 제품 변경 공지","구글클라우드 GCP Cloud Vertex BigQuery GKE Apigee 클라우드 정식출시 미리보기 서비스종료 출시노트","Google Cloud 문서 · CC BY 4.0"),
    "ai_news":("AI 제품과 기업 소식","AI 인공지능 AI뉴스 언어모델 생성형 뉴스 발표 에이전트 로봇","공식 피드와 AI타임스 서지 정보 및 일부 짧은 인용"),
    "it_news":("IT 개발과 인프라 소식","IT 개발 인프라 서버 클라우드 오픈소스 배포 컨테이너 스토리지 네트워크","공식 피드 서지 정보 및 일부 짧은 인용"),
}
WINDOW_KEYS=set(edition.SECTORS)
WORLD_KEYS={"business","sports","science","politics"}


def since(day,n):
    return (date.fromisoformat(day)-timedelta(days=n-1)).isoformat()


def dump(path,data):
    path.write_bytes(json.dumps(data,ensure_ascii=False,indent=2).encode("utf8"))


def settings(recipe):
    if recipe['schema']!=1 or not 14<=recipe["window_days"]<=85:
        raise ValueError("Choose 14 to 85 days within the ECB rolling series")
    if not 1<=recipe["stale_after_days"]<=recipe["headline_days"]<=90:
        raise ValueError("Feed age limits are inconsistent")
    if len(set(recipe["packages"]))!=len(recipe["packages"]) or not all(
            re.fullmatch(r"[a-zA-Z0-9_.-]+",s) for s in recipe["packages"]):
        raise ValueError("Invalid or duplicate PyPI project")
    if any(not item["url"].startswith("https://") for item in recipe["feeds"]):
        raise ValueError("HTTPS feeds required")


def harvest(cache,recipe,day,old=None):
    # Each normal run creates a new cache. Explicit resume only reuses the same inputs.
    if day!=date.today().isoformat():
        raise ValueError("Use frozen data for a previous date")
    dest=cache/day
    dest.mkdir(parents=True,exist_ok=True)
    key=dest/"source-recipe.json"
    if key.exists() and json.loads(key.read_bytes())!=recipe:
        raise ValueError("Different collection recipe. Use a new cache")
    dump(key,recipe)
    start=since(day,recipe["window_days"])
    ref=dest/"base"
    ref.mkdir(exist_ok=True)
    d=dest/str(recipe["window_days"])
    news=d/"news"
    news.mkdir(parents=True,exist_ok=True)
    def domestic():
        if (d/"domestic.ok").exists():
            return
        fetch.crawl(d/"archive",start,day)
        edition.domestic(d/"archive",news,None,start,day)
        (d/"domestic.ok").write_bytes(encode([start,day]))
    def world():
        if (d/"world.ok").exists():
            return
        events=sorted(international.events(start,day),key=lambda r:r["day"],reverse=True)
        international.save_groups(news,events,partial=True)
        (d/"world.ok").write_bytes(encode([start,day]))
    def prices():
        if not (news/"prices.jsonl").exists():
            edition.write(news,"prices",list(markets.observations(start,day,partial=True)))
    def tech():
        if not (dest/"tech.ok").exists():
            techdir=dest/"tech"
            technology.collect(techdir,recipe,day)
            edition.write(techdir,"cloud",changes.cloud(recipe,day,datetime.now(timezone.utc)))
            (dest/"tech.ok").write_bytes(encode(day))
    def reference():
        if not (ref/"wdi.jsonl").exists():
            try:
                indicators.collect(ref)
            except Exception:
                if not old:
                    raise
                copy_reference(old/"wdi.jsonl",ref,day,recipe)
    with ThreadPoolExecutor(6) as pool:
        futures=[pool.submit(f) for f in (domestic,world,prices,tech,reference)]
        futures.append(pool.submit(collect.wiki,ref))
        for f in futures:
            f.result()
    # Long collections can cross midnight. Preserve the start date for every source.
    return dest


def copy_reference(path,ref,day,recipe):
    original=rows(path)
    if not original or any(not since(day,recipe["reference_max_age_days"]+1)<=r["asof"]<=day for r in original):
        raise ValueError("Expired reference cache")
    shutil.copyfile(path,ref/path.name)


def aliases(key,words,items):
    tags=set(words if isinstance(words,list) else words.split())
    for r in items:
        tags.update(r.get("aliases",[]))
        if key.startswith("wiki_"):
            tags.update([r["title"],r["title"].replace(" ","")])
        if key.startswith("kr_"):
            tags.update(re.findall(r"[가-힣A-Za-z]{4,14}",r["title"]))
        if key in ("ai_news","it_news","paper","model","cloud") or key.startswith("world_"):
            tags.update(re.findall(r"\b[A-Z][\w.]{2,24}\b",r["title"]))
        if key in ("model","comparison"):
            for m in re.findall(r"[\w.-]+/([\w.-]+)",r["title"]):
                tags.add(m)
                tags.add(m.split("-")[0])
    return sorted(w for w in tags if 2<=len(w)<=90 and not w.isdecimal())


def prepare(dest,recipe,day,output,partial=False):
    ref=dest/"base"
    tech=dest/"tech"
    news=dest/str(recipe["window_days"])/"news"
    data=output/"data"
    data.mkdir(exist_ok=True,parents=True)
    catalog={}
    def add(key,name,kind,group,words,license_name,items,hits=3):
        if not items:
            return
        dates=[r.get("day",r["asof"]) for r in items]
        raw=b"".join((json.dumps(r,ensure_ascii=False)+"\n").encode("utf8") for r in items)
        target=data/(key+".jsonl")
        if target.exists() and target.read_bytes()!=raw:
            raise ValueError("Refusing to replace "+key)
        if not target.exists():
            with target.open("xb") as f:
                f.write(raw)
        catalog[key]=dict(name=name,kind=kind,group=group,keywords=aliases(key,words,items),
                          license=license_name,start=min(dates),end=max(dates),
                          rows=len(items),sha256=digest(raw),hits=hits)
    for k,(name,words) in edition.SECTORS.items():
        path=news/(k+".jsonl")
        if path.exists():
            add("kr_"+k,"국내 · "+name,"domestic","국내 동향",words,"공공누리 제1유형 · 텍스트 발췌",rows(path),5)
    for k,(name,words,lic) in TECH.items():
        items=rows(tech/(k+".jsonl"))
        group="기술 뉴스" if k.endswith("news") else "기술 사양과 연구"
        add(k,name,k,group,words,lic,items,5)
    models=rows(tech/"model.jsonl")
    prices=rows(news/"prices.jsonl")
    compared=list(changes.compare(models,prices,day))
    add("comparison","발표 수치와 설정값 비교","briefs","비교와 적용","차이 비교 대조 스프레드 MoE 공통관측일","원자료 수치 대조",compared,4)
    for k in sorted(WORLD_KEYS|{"prices"}):
        path=news/(k+".jsonl")
        if path.exists():
            name,words,lic=edition.EXTRAS[k]
            add("world_"+k if k!="prices" else k,name,"world" if k!="prices" else k,
                "해외 사건" if k!="prices" else "경제 통계",words,lic,rows(path),4)
    # Human-reviewed facts retain their true dates. Never relabel old coverage as today's news.
    start=max(since(day,recipe["brief_max_age_days"]),since(day,recipe["window_days"]))
    curated=[r for r in briefs.rows if start<=r["day"]<=day and r["asof"]<=day]
    older=PARENT/"current.tsv"
    if older.exists() and start<=recipe["legacy_reviewed_on"]<=day:
        for line in older.read_text("utf8").splitlines():
            title,text,credit,url=line.split("\t")
            curated.append(dict(asof=recipe["legacy_reviewed_on"],title=title,text=text,url=url,
                                credit=credit+" · 과거 검토본",aliases=title.split()))
    for path in sorted((HERE/"reviewed").glob("*.jsonl")):
        curated.extend(r for r in rows(path) if start<=r["day"]<=day and r["asof"]<=day
                       and r.get("expires","9999-12-31")>=day)
    curated=[r for r in curated if not r["url"].startswith((briefs.OIL,briefs.ECB))]
    add("editorial","검토한 발표와 후속 조치","editorial","비교와 적용",edition.EXTRAS["brief"][1],"원문 근거 편집 요약",curated,4)
    for key,name,words,_ in collect.topics():
        path=ref/(key+".jsonl")
        if partial and not path.exists():
            continue
        add("wiki_"+key,name,"wiki","기초 지식",words,"CC BY-SA 4.0",rows(path))
    if (ref/"wdi.jsonl").exists() or not partial:
        name,words,lic=edition.install.EXTRA["wdi"]
        add("wdi",name,"wdi","경제 통계",words,lic,rows(ref/"wdi.jsonl"))
    practice=[]
    for n,line in enumerate((PARENT/"practice.tsv").read_text("utf8").splitlines(),1):
        title,text=line.split("\t")
        practice.append(dict(title=title,text=text,url="urn:dualcontext:practice:"+digest(line.encode())[:16],
                       credit="자체 작성 가상 계산 예제",asof=recipe["legacy_reviewed_on"]))
    name,words,lic=edition.install.EXTRA["practice"]
    add("practice",name,"practice","비교와 적용",words,lic,practice)
    return catalog


def scenarios(data):
    candidates=[r for r in rows(data/"model.jsonl") if r["config"].get("num_experts_per_tok") and r["config"].get("max_position_embeddings")]
    model=next((r for r in candidates if r["model_id"].startswith("Qwen/")),next(iter(candidates),None))
    cases=[]
    if model:
        facts=model["config"]
        cases.append(dict(query=model["model_id"]+" 모델의 max_position_embeddings와 토큰당 선택 전문가 수는?",
            terms=[str(facts['max_position_embeddings']),str(facts['num_experts_per_tok'])+"개"],urls=[model["url"]]))
    packages=rows(data/"pypi.jsonl")
    package=next((r for r in packages if r["project"]=="transformers"),packages[0])
    cases.append(dict(query=f"수집 시점 PyPI {package['project']}의 최신 정식 버전과 필요한 Python 버전은?",
        terms=[package["version"],*package["requires_python"][:1]],urls=[package["url"]]))
    pairs=[r for r in rows(data/"comparison.jsonl") if "MoE" in r["title"]]
    if pairs:
        r=next((r for r in pairs if "와 Qwen/" in r["title"] and r["title"].startswith("deepseek-ai/")),pairs[0])
        match=re.search(r"각각 (\d+)개와 (\d+)개",r["text"])
        cases.append(dict(query=r["title"]+"에서 토큰당 선택 전문가 수를 각각 알려줘.",
            terms=[k+"개" for k in match.groups()],urls=[r["url"],*r["related"]]))
    local=[r for r in rows(data/"ai_news.jsonl") if r["source"]=="AI타임스"]
    if local:
        r=next((x for x in local if "맥용 제미나이" in x["title"]),local[0])
        words=r["title"].split(" · ",1)[1].split()
        if len(words)>=4:
            if "맥용 제미나이" in r["title"]:
                cases.append(dict(query=r["day"]+" AI타임스 보도에서 맥용 제미나이 컴퓨터 유즈 무료 제공 대상에 한국도 포함돼?",
                    terms=["한국","포함"],urls=[r["url"]]))
            else:
                cases.append(dict(query=r["day"]+" AI타임스 기사 중 '"+" ".join(words[:3])+"'의 나머지 제목은?",
                    terms=[words[-1].strip(".,")],urls=[r["url"]]))
    cloud=rows(data/"cloud.jsonl")
    if cloud:
        r=next((x for x in cloud if "Classic Explorer" in x["text"]),cloud[0])
        words=r["text"].split("\n")[-1].split()
        if "Classic Explorer" in r["text"]:
            cases.append(dict(query=r["day"]+" Google Cloud 공지에서 BigQuery Studio의 탐색 탭과 Add data 버튼 위치가 어떻게 바뀌었어?",
                terms=["Classic Explorer","Add data"],urls=[r["url"]]))
        else:
            cases.append(dict(query=r["day"]+" Google Cloud "+r["product"]+" "+" ".join(words[:6])+" 변경점은?",
                terms=[words[-2].strip(".,")],urls=[r["url"]]))
    cases.append(dict(query="지금 우리 공장 정문 앞 주유소 실시간 휘발유 판매가격은?",terms=[],urls=[]))
    return cases


def assemble(dest,recipe,day,output,slug):
    settings(recipe)
    slug_check(slug)
    if (output/"manifest.json").exists():
        raise ValueError("Choose a new output directory")
    if dest.name!=day:
        raise ValueError("Cache date mismatch")
    catalog=prepare(dest,recipe,day,output)
    data=output/"data"
    start=since(day,recipe["window_days"])
    health=json.loads((dest/"tech/health.json").read_bytes())
    health["start"]=start
    health["latest"]={}
    health["record_counts"]=dict(Counter())
    health["distinct_domestic"]=len({r["url"] for k in catalog if k.startswith("kr_") for r in rows(data/(k+".jsonl"))})
    counts=Counter()
    for k,d in catalog.items():
        kind=d["kind"]
        counts[kind]+=d["rows"]
        health["latest"][kind]=max(health["latest"].get(kind,""),d["end"])
        if kind in ("domestic","world","prices") and d["start"]<start:
            raise ValueError("Outside collection window "+k)
        if kind in ("model","pypi","paper","ai_news","it_news","cloud","domestic","world","prices"):
            if any(r["asof"]!=day for r in rows(data/(k+".jsonl"))):
                raise ValueError("Snapshot date mismatch "+k)
    health["record_counts"]=dict(counts)
    health["wdi_collected"]=catalog["wdi"]["start"]
    health["reference_fallback"]=catalog["wdi"]["start"]!=day
    if catalog['wdi']['start']<since(day,recipe['reference_max_age_days']+1):
        raise ValueError("Expired WDI")
    if any(d["start"]!=day for d in catalog.values() if d["kind"]=="wiki"):
        raise ValueError("Wrong reference date")
    for kind in ("domestic","world","paper","cloud","model","pypi","ai_news","it_news"):
        if health["latest"].get(kind,"")<since(day,recipe["stale_after_days"]+1):
            raise ValueError("Stale source "+kind)
    if len({r["source"] for r in rows(data/"ai_news.jsonl")})<recipe["min_ai_feeds"] or len(
            {r["source"] for r in rows(data/"it_news.jsonl")})<recipe["min_it_feeds"]:
        raise ValueError("Too few active feeds")
    health["last_observation"]={}
    for r in rows(data/"prices.jsonl"):
        series=r["title"].split("월 ",1)[-1]
        health["last_observation"][series]=max(r["day"],health["last_observation"].get(series,""))
    if len(health["last_observation"])!=6 or min(health["last_observation"].values())<since(day,recipe["stale_after_days"]+1):
        raise ValueError("Missing or stale markets")
    if set(recipe["required"])-set(counts):
        raise ValueError("Incomplete mandatory families")
    dump(output/"health.json",health)
    dump(output/"recipe.json",recipe)
    dump(output/"graph.json",graph(slug))
    dump(output/"cases.json",scenarios(data))
    manifest=dict(schema=1,project=slug,asof=day,start=start,groups=GROUPS,datasets=catalog,
      rows=sum(counts.values()),hashes={name:digest((output/name).read_bytes()) for name in
            ["health.json","recipe.json","graph.json","cases.json"]})
    dump(output/"manifest.json",manifest)
    validate(output)
    print("verified",slug,len(catalog),manifest["rows"],dict(counts),flush=True)


def pack(output):
    manifest=validate(output)
    bundle=output.with_suffix(".zip")
    sources=[PARENT/name for name in ("collect.py","indicators.py","install.py","probe.py","practice.tsv","current.tsv","topics.txt")]
    sources.extend(PARENT/"news"/name for name in ("edition.py","fetch.py","international.py","markets.py","briefs.py"))
    sources.extend(HERE/name for name in ("build.py","release.py","technology.py","changes.py","check.py","worker.py","refresh.py",
                  "graph-template.json","README.md","requirements.txt","tests.py"))
    sources.extend(sorted((HERE/"reviewed").glob("*.jsonl")))
    with ZipFile(bundle,"x",ZIP_DEFLATED) as archive:
        for key in manifest["datasets"]:
            archive.write(output/"data"/(key+".jsonl"),"data/"+key+".jsonl")
        for name in ["manifest.json","recipe.json","health.json","cases.json","graph.json","evaluation.json"]:
            if (output/name).exists():
                archive.write(output/name,name)
        archive.write(output/"recipe.json","scripts/commonsense/recipe/recipe.json")
        for path in sources:
            archive.write(path,"scripts/commonsense/"+path.relative_to(PARENT).as_posix())
        archive.write(HERE/"README.md","README.md")
    checksum=digest(bundle.read_bytes())
    bundle.with_suffix(".zip.sha256").write_text(checksum+"  "+bundle.name+"\n",encoding="utf8")
    print(bundle,checksum)


def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("folder",type=Path,help="New output directory")
    ap.add_argument("--recipe",type=Path,default=HERE/"recipe.json")
    ap.add_argument("--cache",type=Path,help="Resume the same day's collection in this cache")
    ap.add_argument("--previous-data",type=Path,help="Optional recent WDI fallback")
    ap.add_argument("--project")
    ap.add_argument("--install",action="store_true",help="Also create and publish on this machine")
    ap.add_argument("--pack-only",action="store_true")
    args=ap.parse_args()
    if args.pack_only:
        return pack(args.folder)
    if args.folder.exists() or args.folder.with_suffix(".zip").exists():
        raise ValueError("Use a new folder for each edition")
    recipe=json.loads(args.recipe.read_bytes())
    settings(recipe)
    day=date.today().isoformat()
    slug=args.project or "commonsense-ko-r"+datetime.now().strftime("%y%m%d%H%M%S")
    slug_check(slug)
    cache=args.cache or args.folder.parent/(args.folder.name+"-sources")
    dest=harvest(cache,recipe,day,args.previous_data)
    assemble(dest,recipe,day,args.folder,slug)
    pack(args.folder)
    if args.install:
        apply(args.folder,"install","dualcontextrust-app-1",3600)


if __name__=="__main__":
    main()
