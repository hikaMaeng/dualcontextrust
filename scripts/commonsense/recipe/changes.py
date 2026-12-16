"""Dated cloud changes and calculated comparisons from the harvested facts."""
from collections import Counter
from datetime import date
from decimal import Decimal
import re
from technology import get, etree, html, norm, SKIP, stamp, terms, record

FEED="https://cloud.google.com/feeds/gcp-release-notes.xml"


def cloud(recipe,cutoff,now):
    root=etree.fromstring(get(FEED,True),etree.XMLParser(resolve_entities=False,no_network=True))
    rows=[]
    seen=set()
    per_product=Counter()
    for e in root.xpath("//*[local-name()='entry']"):
        dt=stamp(e.findtext("{*}updated"))
        if dt>now or not 0 <= (date.fromisoformat(cutoff)-dt.date()).days < recipe["headline_days"]:
            continue
        day=dt.date().isoformat()
        url=e.find("{*}link").get("href")
        product=None
        doc=html.fragment_fromstring(e.findtext("{*}content"),create_parent=True)
        for el in doc:
            if el.tag=="h2":
                product=norm(el.text_content())
            if el.tag!="h3" or not product or per_product[product]>=5:
                continue
            kind=norm(el.text_content())
            if kind.lower() not in ("feature","change","announcement","deprecation","breaking","deprecated","issue","fixed"):
                continue
            paragraphs=[]
            for p in el.itersiblings():
                if p.tag in ("h2","h3"):
                    break
                t=norm(p.text_content())
                if t and len(t)+sum(map(len,paragraphs))<870:
                    paragraphs.append(t)
                elif t:
                    break
            body=" ".join(paragraphs)
            if len(body)<65 or SKIP.search(product+" "+body):
                continue
            status=[]
            for pat,label in [(r"\bpreview\b","미리보기 언급"),(r"generally available|\bGA\b","정식 제공 언급"),
                              (r"deprecated|deprecation|discontinued","지원 종료 관련"),(r"breaking change","호환성 변경")]:
                if re.search(pat,body,re.I):
                    status.append(label)
            tags=terms(product+" "+body[:180],recipe)
            header=f"{day} Google Cloud {product} · {kind} "+", ".join(status)
            if (header,body) in seen:
                continue
            seen.add((header,body))
            rows.append(record(day,header+" · "+body[:64],header+"\n"+body,url,
                "Google Cloud release notes · 발췌 및 색인어 추가 · CC BY 4.0 https://creativecommons.org/licenses/by/4.0/",
                cutoff,[product,*tags,*status],product=product,category=kind))
            per_product[product]+=1
            if len(rows)>=recipe['cloud_limit']:
                return rows
    return rows


def compare(models,prices,cutoff):
    # Use concrete revisions and shared fields. Do not infer benchmark rankings.
    primary={}
    for r in models:
        m=r["model_id"]
        if "num_experts_per_tok" in r["config"] and "max_position_embeddings" in r["config"]:
            primary.setdefault(m.split("/")[0],r)
    items=list(primary.values())
    for i,r in enumerate(items):
        for s in items[i+1:]:
            a,b=r["config"],s["config"]
            k="num_experts_per_tok"
            j="max_position_embeddings"
            name=r["model_id"]+"와 "+s["model_id"]
            body=(f"{cutoff} 수집본에서 {name}의 토큰당 선택 전문가 수는 각각 {a[k]}개와 {b[k]}개다. "
                  f"max_position_embeddings는 각각 {a[j]}와 {b[j]}다. "
                  "모델 설정값 비교다. 추론 서버의 실제 최대 입력 길이나 처리 속도는 별도 측정이 필요하다.")
            yield record(max(r["day"],s["day"]), name+" MoE 비교",body,r["url"],
                         "모델 설정 대조 · 두 번째 설정 "+s["url"],cutoff,r["aliases"]+s["aliases"],related=[s["url"]])
    obs={}
    for r in prices:
        key="브렌트유" if "rbrted" in r["url"] else "WTI" if "rwtcd" in r["url"] else ""
        if not key:
            continue
        for d,v in re.findall(r"(\d+)일 ([\d,.]+)",r["text"].partition("일별 값")[2]):
            obs.setdefault(key,{})[r["day"][:8]+d.zfill(2)]=Decimal(v.replace(",","").rstrip("."))
    common=sorted(set(obs.get("브렌트유",{}))&set(obs.get("WTI",{})))
    if common:
        last=common[-1]
        a,b=obs["브렌트유"][last],obs["WTI"][last]
        url="https://www.eia.gov/dnav/pet/hist/"
        yield record(last,"브렌트유와 WTI 최근 공통 관측일 가격 차이",
            f"마지막 공통 관측일 {last}의 현물은 배럴당 브렌트유 {a}달러, WTI {b}달러다. 브렌트유에서 WTI를 뺀 가격 차이는 {a-b:.2f}달러다.",
            url+"rbrted.htm","미국 EIA 일별 현물 대조 · "+url+"rwtcd.htm",cutoff,["브렌트","WTI","스프레드"],related=[url+"rwtcd.htm"])
