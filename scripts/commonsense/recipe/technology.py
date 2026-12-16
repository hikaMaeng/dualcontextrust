"""Structured technical evidence from official feeds, public registries and papers."""
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timedelta, timezone
from email.utils import parsedate_to_datetime
import json
import re
import time
from urllib.parse import urlparse

from lxml import etree, html
import requests
from packaging.version import Version, InvalidVersion

UTC = timezone.utc
KST = timezone(timedelta(hours=9))
HF = "https://huggingface.co/"
SKIP = re.compile(r"malware|exploit|ransomware|zero.day|CVE-\d|vulnerabilit|jailbreak|uncensored|abliterated|weapons?|missile|military|biosecurity|pathogen|protein design|virus|phishing|악성코드|취약점|해킹|무기|방산|미사일|바이러스|병원체|유전자 편집|탈옥",re.I)


def get(url, raw=False):
    for attempt in range(3):
        try:
            r = requests.get(url, headers={"User-Agent":"DualContext-public-metadata/1.0"},timeout=(6,18))
            r.raise_for_status()
            return r.content if raw else r.json()
        except (requests.RequestException,ValueError):
            if attempt == 2 or (isinstance(locals().get("r"),requests.Response) and r.status_code in (401,403,404)):
                raise
            time.sleep(2**attempt)


def stamp(value):
    try:
        dt = datetime.fromisoformat(value.replace("Z","+00:00"))
    except ValueError:
        dt = parsedate_to_datetime(value)
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=KST)
    return dt


def norm(text):
    return re.sub(r"\s+"," ",text or "").strip()


def terms(text,recipe):
    keywords = set()
    for key,names in recipe["terms"].items():
        if key.lower() in text.lower() or any(s.lower() in text.lower() for s in names.split()):
            keywords.update([key,*names.split()])
    return sorted(keywords)


def record(day, title, body, url, credit, cutoff, keywords, **extra):
    return dict(day=day,title=title,text=body,url=url,credit=credit,asof=cutoff,
                aliases=sorted(set(keywords)),**extra)


def feedspec(feed,recipe,cutoff,now):
    root = etree.fromstring(get(feed["url"],True),etree.XMLParser(resolve_entities=False,no_network=True))
    rows = []
    start = (date.fromisoformat(cutoff)-timedelta(days=recipe["headline_days"]-1)).isoformat()
    for node in root.xpath("//*[local-name()='item' or local-name()='entry']"):
        def field(tag):
            return norm(node.xpath("string(./*[local-name()='"+tag+"'])"))
        title = field("title")
        published = field("pubDate") or field("published") or field("updated")
        url = field("link") or node.xpath("string(./*[local-name()='link'][@rel='alternate']/@href)") or node.xpath("string(./*[local-name()='link']/@href)")
        if not published or not title or urlparse(url).scheme not in ("http","https"):
            continue
        dt = stamp(published)
        day = dt.date().isoformat()
        if day < start or day > cutoff or dt > now or SKIP.search(title):
            continue
        desc = field('description') or field('summary') or field('content')
        if desc:
            desc = norm(html.fragment_fromstring(desc,create_parent=True).text_content())
        if SKIP.search(desc[:350]):
            continue
        # Store a short identifying excerpt only when a complete sentence fits.
        first = re.split(r"(?<=[.!?])\s+",desc)[0]
        if len(first)>185 or len(first.split())>22 or not first.endswith(('.', '!', '?')) or first == title or feed['name']=='AI타임스':
            first=""
        tags = terms(title+" "+first,recipe)
        product = norm(feed["name"]+" "+" ".join(tags[:7]))
        context = f"{day} {product} · {title}"
        if first:
            context += "\n"+first
        rows.append(record(day,day+" "+feed["name"]+" · "+title,context,url,feed["name"]+" · RSS/Atom 발표 제목 및 서지 정보"+(" · 요지 첫 문장" if first else ""),cutoff,
                    [feed["name"],*tags],published=dt.isoformat(),source=feed["name"]))
    rows.sort(key=lambda r:r["published"],reverse=True)
    if not rows or (date.fromisoformat(cutoff)-date.fromisoformat(max(r["day"] for r in rows))).days > recipe["stale_after_days"]:
        raise ValueError("empty or stale feed")
    return rows


def package(name,recipe,cutoff,now):
    doc = get("https://pypi.org/pypi/"+name+"/json")
    releases=[]
    for version,files in doc["releases"].items():
        try:
            v=Version(version)
        except InvalidVersion:
            continue
        if v.is_prerelease or v.is_devrelease or v.local:
            continue
        usable = [f for f in files if not f.get("yanked") and
                  f["upload_time"][:10]<=cutoff and stamp(f["upload_time_iso_8601"])<=now]
        if usable:
            releases.append((v,version,min(f["upload_time"][:10] for f in usable),usable))
    if not releases:
        raise ValueError("No stable release")
    releases.sort(reverse=True)
    _,version,day,files = releases[0]
    requires = sorted({f["requires_python"] for f in files if f.get("requires_python")})
    wheels = [f["filename"] for f in files if f["packagetype"]=="bdist_wheel"]
    platforms = sorted({x for w in wheels for x in ["manylinux","musllinux","macosx","win32","win_amd64","win_arm64","-any.whl"] if x in w})
    previous = [ver+"("+d+")" for _,ver,d,_ in releases[1:4]]
    label = f"{name} {version}"
    body = (f"{cutoff} 조회 기준 PyPI의 {name} 최신 정식 버전은 {version}이며 첫 유효 파일 등록일은 {day}이다. "
            + ("배포 파일의 Python 버전 조건은 "+" 또는 ".join(requires)+"이다. " if requires else "Python 버전 조건은 미표기다. ")
            + f"휠 파일은 {len(wheels)}개다. "
            + ("휠 플랫폼 표기는 "+", ".join(platforms).replace("-any.whl","any")+"이다. " if platforms else "")
            + ("버전 순으로 앞선 정식판은 "+", ".join(previous)+"이다." if previous else ""))
    return record(day,label+" · Python 지원 조건과 이전 릴리스",body,
            f"https://pypi.org/project/{name}/{version}/","PyPI · 공개 배포 파일 메타데이터 · 사전판 및 철회 파일 제외",
            cutoff,[name,*terms(name,recipe)],version=version,requires_python=requires,wheel_count=len(wheels),
            previous=previous,project=name)


def model(mid,recipe,cutoff,now):
    meta=get(HF+"api/models/"+mid)
    sha=meta['sha']
    if not re.fullmatch("[0-9a-f]{40}",sha) or meta.get("gated") or meta.get("private"):
        raise ValueError("not public")
    dt=stamp(meta["lastModified"])
    if dt>now or dt.date().isoformat()>cutoff:
        raise ValueError("newer revision")
    url=HF+mid+"/blob/"+sha+"/config.json"
    config=get(HF+mid+"/raw/"+sha+"/config.json")
    core=config.get("text_config") or config.get("language_config") or config
    if not isinstance(core,dict):
        raise ValueError("configuration not recognized")
    fields=[
        ("model_type","구조"),("num_hidden_layers","레이어 수"),("hidden_size","은닉 차원"),
        ("num_attention_heads","어텐션 헤드 수"),("num_key_value_heads","KV 헤드 수"),
        ("max_position_embeddings","최대 위치 수(max_position_embeddings)"),
        ("num_experts","전문가 수"),("n_routed_experts","라우팅 전문가 수"),
        ("num_experts_per_tok","토큰당 선택 전문가 수"),("sliding_window","슬라이딩 윈도"),
        ("vocab_size","어휘 크기"),("torch_dtype","torch_dtype"),("dtype","dtype")]
    facts={k:core[k] for k,_ in fields if type(core.get(k)) in (int,float,str)}
    if len(facts)<3:
        raise ValueError("too few fields")
    license_name=(meta.get('cardData') or {}).get('license') or "미표기"
    specs=", ".join(f"{label} {facts[k]}" for k,label in fields if k in facts)
    day=dt.date().isoformat()
    body=(f"{mid} 모델의 {day} 저장소 리비전에서 확인한 텍스트 설정은 {specs}이다. "
          f"모델 카드의 라이선스 표기는 {license_name}이다. 설정의 최대 위치 수와 실제 서버가 제공하는 컨텍스트 길이는 다를 수 있다.")
    names=[mid,mid.split('/')[1],*terms(mid,recipe)]
    return record(day,mid+" · 모델 구조, 컨텍스트와 라이선스",body,url,
        "Hugging Face · 모델 설정값과 카드 메타데이터 · 수정일 기준",cutoff,names,
        config=facts,model_id=mid,revision=sha,license_label=license_name,
        related=[HF+mid+"/tree/"+sha])


def papers(recipe,cutoff,now):
    data=get(HF+"api/daily_papers?limit=100")
    rows=[]
    for entry in data:
        paper=entry["paper"]
        pid=paper['id']
        dt=stamp(paper["publishedAt"])
        day=dt.date().isoformat()
        if not re.fullmatch(r"\d{4}\.\d{4,6}",pid) or dt>now or not 0 <= (date.fromisoformat(cutoff)-dt.date()).days < recipe["headline_days"]:
            continue
        title=norm(paper["title"])
        summary=norm(paper.get('summary'))
        if SKIP.search(title+" "+summary):
            continue
        keywords=terms(title+" "+summary[:200],recipe)
        links=[s for s in (paper.get("projectPage"),paper.get("githubRepo")) if isinstance(s,str) and s.startswith("https://")]
        text=f"{day} arXiv {pid} · {title}\n연구 주제 검색어 {' '.join(keywords)}. "
        measurements=[s for s in re.split(r"(?<=[.!?])\s+",summary) if re.match(r"[A-Z]",s) and re.search(r"\d+(?:\.\d+)?(?:%|×|x\b)",s) and len(s.split())<=22 and len(s)<220 and s.endswith(".")]
        if measurements:
            text+="논문 저자가 보고한 수치이며 독립 검증 전이다. "+measurements[0]
        elif links:
            text+="연구진이 공개한 관련 자료 "+links[0]
        else:
            text+="논문 서지 정보이며 성능 검증 결과는 포함하지 않는다."
        rows.append(record(day,day+" AI 논문 · "+title,text,"https://arxiv.org/abs/"+pid,
                    "arXiv · Hugging Face Daily Papers · 논문 제목 및 서지 정보"+(" · 저자 초록 중 한 문장" if measurements else ""),
                    cutoff,[pid,*keywords],related=links))
        if len(rows)>=recipe["papers"]:
            break
    return rows


def collect(folder, recipe, cutoff, now=None):
    now=now or datetime.now(UTC)
    errors={}
    counts={}
    output=defaultdict(list)
    def work(job):
        key,source,fn,arg=job
        try:
            batch=fn(arg,recipe,cutoff,now)
            return (key,source,batch if isinstance(batch,list) else [batch],None)
        except (requests.RequestException,ValueError,KeyError,TypeError,etree.Error) as exc:
            return key,source,[],type(exc).__name__+": "+str(exc)[:130]
    def process(jobs):
        with ThreadPoolExecutor(5) as pool:
            for key,source,batch,error in pool.map(work,jobs):
                if error:
                    errors[source]=error
                else:
                    counts[source]=dict(rows=len(batch),latest=max(r['day'] for r in batch))
                    output[key].extend(batch)
    folder.mkdir(exist_ok=True,parents=True)
    jobs=[(f['group'],f['name'],feedspec,f) for f in recipe['feeds']]
    jobs.extend(('pypi',name,package,name) for name in recipe['packages'])
    process(jobs)
    print("sources",counts.keys(),errors,flush=True)
    output["paper"]=papers(recipe,cutoff,now)
    ids=[]
    for item in get(HF+"api/models?sort=trendingScore&limit=200"):
        mid=item["id"]
        if (mid.split("/")[0].lower() in {org.lower() for org in recipe["model_publishers"]}
                and not SKIP.search(mid) and not re.search(r"gguf|comfy|lora|mlx|diffusers",mid,re.I)
                and re.fullmatch(r"[\w.-]+/[\w.-]+",mid)):
            ids.append(mid)
    for i in range(0,min(len(ids),recipe['models']*3),8):
        process([("model",mid,model,mid) for mid in ids[i:i+8]])
        if len(output["model"])>=recipe["models"]:
            break
    output['model']=output['model'][:recipe['models']]
    for key in ("ai_news","it_news","pypi","model","paper"):
        seen=set()
        unique=[]
        for row in sorted(output[key],key=lambda r:r["day"],reverse=True):
            if row["url"] not in seen:
                unique.append(row)
                seen.add(row["url"])
        output[key]=unique
        print(key,len(unique),flush=True)
    log=dict(errors=errors,sources=counts,collected_at=now.isoformat())
    (folder/"health.json").write_text(json.dumps(log,ensure_ascii=False,indent=2),"utf8")
    for key in ("ai_news","it_news"):
        if len({r['source'] for r in output[key]})<recipe["min_"+key[:2]+"_feeds"]:
            raise ValueError(f"Insufficient independent sources: {key}")
    if len(output['model'])<min(5,recipe["models"]) or not output['paper'] or len(output['pypi'])<len(recipe['packages'])*.8:
        raise ValueError("Incomplete technology harvest. See health.json")
    for key,rows in output.items():
        (folder/(key+".jsonl")).write_text("".join(json.dumps(r,ensure_ascii=False)+"\n" for r in rows),"utf8",newline="\n")
