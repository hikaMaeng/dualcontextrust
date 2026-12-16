"""Prepare dated, paragraph-preserving excerpts, then use the project's native build worker."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT.parent))
import install

SLUG = "commonsense-ko-news261216"
install.NAME = "시사와 산업 동향 · 2026-12-16"
CUTOFF = "2026-12-16"
# Match the headline first, and use the issuing agency when no topic matches.
SECTORS = {
    "energy": ("에너지·전력·탄소", "석탄 석유 기름값 유가 주유소 휘발유 경유 원유 전력 전기요금 태양광 신재생 재생에너지 풍력 발전소 발전기 계통 온실가스 탄소 배출권 탈탄소 수소 LNG 전원 원전 기후위기 에너지 연료"),
    "work": ("일자리·노동·인구", "고용 취업 청년쉬었음 쉬었음 노동 일자리 산재 산안 근로 정년 안전보건 임금 퇴직 실업 취업자 고령화 인구 출생 저출생 출산율 고용률 구직 채용 일경험"),
    "digital": ("AI·디지털·과학", "AI 인공지능 데이터센터 전력반도체 클라우드 통신 디지털 양자 컴퓨팅 과학 연구개발 위성 우주 누리호 달착륙선 소프트웨어 플랫폼 초고속 국가데이터 정보보호 개인정보 GPU 로봇 모두의AI 딥페이크 데이터개방"),
    "industry": ("기업·산업·공급망", "현대차 미래차 전기차 자동차 반도체 배터리 중소기업 대기업 중견기업 공급망 스타트업 창업 벤처 소상공인 전통시장 제조 공장 산업단지 산단 소재 부품 창업가 상생 납품 화학 조선업 철강 핵심광물 기업투자 산업혁신 소공인 특허 기술혁신 사업화"),
    "trade": ("통상·수출·외교", "수출 수입 무역 통상 관세 FTA APEC G20 정상회담 외교 다자협력 통관 유엔 국제협력 ODA 경제협력 한중관계 대통령 정상회의 영국총리 회동"),
    "macro": ("경제·세금·금융", "경기동향 금리 금융 대출 소비자물가 물가 예산 경제성장 경제전망 성장률 증시 증권 주식 펀드 환율 원달러 한국은행 세금 세제 소득공제 연말정산 세액 공제 현금영수증 과세 국세 부가세 법인세 조세 가계부채 추경 재정 가계소득 GDP OECD 내수 소비동향 민생경제 가계동향"),
    "land": ("물류·교통·주거", "부산항 항만 해운 물동량 TEU 물류 철도 고속철 KTX SRT 도로 고속도로 지하철 대중교통 교통 항공 공항 노선 택시 자율주행 화물 건설 부동산 임대차 주거 아파트 주택 전세 청약 공급물량 특별공급 신도시 수도권 GTX 녹지"),
    "life": ("생활·복지·보건", "복지 의료 병원 요양 연금 건강보험 의료급여 사회보장 장애인 돌봄 보육 양육 아동 저소득 출산 가족 노인 환자 건강 진료 기초생활 가구 지원금 청년적금 보건"),
    "green": ("환경·식품·농수산", "농업 농촌 농가 농산물 농사 영농 농민 쌀값 김장 농식품 식품 수산 어업 어촌 축산 생태 산림 환경 물관리 수자원 가뭄 수돗물 하천 기후 폐기물 재활용 플라스틱 미세먼지 먹거리 해양"),
    "culture": ("교육·문화·지역", "학원 대학 교육 학생 교사 학교 장학금 수능 학자금 문화 관광 여행 체육 스포츠 한류 콘텐츠 예술 유산 문화재 도서관 지역축제 지방소멸 인재양성 지방대"),
    "public": ("행정·제도·사회", "행정 정부24 행안부 인감증명서 민원 주민등록 입법 재산조회 공공기관 지자체 지방정부 사법 공무원 지방자치 지역 균형발전 소방 안전 재난 국가시험 행정안전부 인권 제도 민생"),
}
EXTRAS = {
    "prices": ("국제유가·환율 시계열", "WTI 브렌트 유가 원유 현물 환율 ECB 달러당 엔화 위안화 유로화 원달러 원화 외환 환산", "ECB / EIA 수치 재계산"),
    "business": ("해외 기업과 경제", "세계 해외 국제 경제 시장 인수 합병 리콜 물가 공급망 교역 희토류 투자 관세 유가 의류 봉제 공장 임금 시위 은행 결제 유럽중앙은행", "CC BY-SA 4.0"),
    "science": ("해외 과학·기후·건강", "세계 해외 과학 우주 기후 기술 발견 연구 관측 건강 환경 탐사 필리핀 바다거북 페루 보건 비상사태 산불 두바이 오염 야생동물 장애 정전 에볼라 홍역", "CC BY-SA 4.0"),
    "politics": ("국제관계와 선거", "선거 정치 총리 대통령 선출 의회 정상회담 외교 조약 무역협정 개표 선거구 주지사 투표 사퇴 사임 선거인단 개헌 상원 하원 몰도바 보우소나루", "CC BY-SA 4.0"),
    "sports": ("세계 스포츠·문화", "스포츠 월드컵 대회 우승 선수 올림픽 챔피언 축구 야구 문화 예술 수상 노벨상 영화 메리엄웹스터 올해의단어 사전 피겨 스케이팅 그랑프리 포뮬러 F1 FIFA 메이저리그 MLB", "CC BY-SA 4.0"),
    "brief": ("주요 쟁점과 후속 조치", "데이터센터 모덱서스 삼성전자 현대차 반도체 석탄 안보전원 연준 기준금리 고용률 취업자 무역수지 수출 부산항 석유 최고가격 온실가스 철도 AI윤리 영농형 태양광 냉각 2027년예산 전력기본계획", "발표·보도 원문에 근거한 자체 요약"),
}
BLOCK = re.compile(r"지뢰|무기체계|총포|미사일|방산|무기류|총기|군용|전투기|사격|공격기법|배양법|무단전재|전재 및 재배포")
CATALOG = {**{prefix+k: (label+name, words, "공공누리 제1유형 · 텍스트 발췌")
              for prefix,label in [("", "12월 "), ("prior_", "10~11월 ")]
              for k,(name,words) in SECTORS.items()}, **EXTRAS}


def compact(s):
    return re.sub(r"[\s·\-]", "", s).lower()


def classify(title, publisher):
    title = compact(title)
    exceptions = {
        "영농형": "energy", "태양광": "energy", "모두의ai": "digital", "항만": "land",
        "부산항": "land", "청년쉬었음": "work", "연말정산": "macro", "현금영수증": "macro",
        "현장대기": "digital", "데이터센터": "digital", "4대궁": "culture",
        "한류": "culture", "고속철": "land", "산업재해": "work", "의료급여": "life",
    }
    for needle, key in exceptions.items():
        if needle in title:
            return key
    def best(text):
        return max((sum(len(word) for word in words.split() if word.lower() in text), key)
                   for key, (_,words) in SECTORS.items())
    score, key = best(title)
    if score == 0:
        score, key = best(compact(publisher))
    return key if score else "public"


def split(paragraphs):
    pieces, current = [], ""
    for paragraph in paragraphs:
        if len(paragraph) > 760:
            sentences = re.split(r"(?<=[.!?])\s+", paragraph)
        else:
            sentences = [paragraph]
        for sentence in sentences:
            if len(sentence) > 1100:
                continue
            if current and len(current) + len(sentence) > 670:
                pieces.append(current)
                current = ""
            current = (current + " " + sentence).strip()
    if current:
        if pieces and len(current) < 130 and len(pieces[-1]) + len(current) < 860:
            pieces[-1] += " " + current
        else:
            pieces.append(current)
    return pieces


def write(folder, key, rows):
    if not rows:
        raise ValueError(key)
    raw = "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows).encode("utf8")
    path = folder / (key + ".jsonl")
    if not path.exists():
        with path.open("xb") as f:
            f.write(raw)
    elif raw != path.read_bytes():
        raise ValueError(f"Different snapshot already exists: {key}")
    print(key, len(rows), len({r["url"] for r in rows}), flush=True)


def domestic(src, dest, recent, start="2026-10-01", cutoff=CUTOFF):
    sets, seen = defaultdict(list), set()
    docs = sorted((json.loads(f.read_bytes()) for f in src.glob("*.json")),
                  key=lambda d: (d["day"],d["url"]), reverse=True)
    for doc in docs:
        day, title, agency = doc["day"], doc["title"], doc["publisher"]
        if recent is not None and recent != (day >= "2026-12-01"):
            continue
        if not start <= day <= cutoff or BLOCK.search(title):
            continue
        # Avoid duplicating republished leads and ephemeral publicity.
        if any(t in title for t in ("포토", "카드뉴스", "개막식 참석", "치사 전문", "기념사 전문", "축사 전문")):
            continue
        key = classify(title, agency)
        if doc["url"].endswith("148977570"):
            key = "digital"
        paras = [p for p in doc["paragraphs"] if not BLOCK.search(p)]
        signature = compact("".join(paras))[:150]
        if len(signature) < 100 or signature in seen:
            continue
        seen.add(signature)
        if recent is False:
            key = "prior_" + key
        parts = split(paras)
        for i, body in enumerate(parts,1):
            if len(body) < 80:
                continue
            sets[key].append(dict(title=f"{day} {title} [{i}/{len(parts)}]",
                text=f"{day} {agency} 발표 기사 · {title}\n{body}", day=day,
                asof=cutoff, url=doc["url"], credit=f"대한민국 정책브리핑 · {agency} · 공공누리 제1유형 · 본문 발췌"))
    for key, rows in sets.items():
        write(dest, key, rows)


def project(slug):
    return install.Project(slug, "dualcontextrust-app-1")


def publish(p, folder, config):
    builds = {r["name"]: r for r in p.status() if r["status"] == "ready" and r["active"]}
    if set(builds) != {v[0] for v in CATALOG.values()}:
        raise ValueError("Missing or unexpected builds")
    config["groups"], config["routers"] = [], []
    for i,(name,top) in enumerate([("12월 국내 보도",2),("국제 뉴스",2),("시장 관측값",1),("쟁점별 비교",1),("10~11월 국내 보도",2)],1):
        config["groups"].append(dict(id=i, name=name, routerId=i))
        config["routers"].append(dict(id=i, name=name, stage=dict(steps=[dict(type="keyword",topK=top,parts=True)])))
    for i,(key,(name,words,_)) in enumerate(CATALOG.items(),1):
        b = builds[name]
        rows = [json.loads(s) for s in (folder / (key + ".jsonl")).read_text("utf8").splitlines()]
        if b["vectors"] != len(rows) or b["chunks"] != len(rows):
            raise ValueError(name)
        keywords = set(words.split())
        for r in rows:
            keywords.update(r.get("aliases", []))
        if "데이터센터" in keywords:
            keywords.update(["데이터 센터","AIDC"])
        if key == "sports":
            keywords.update(["올해의 단어", "메리엄 웹스터"])
        if key in ("business", "science", "politics", "sports"):
            keywords.update(term for r in rows for term in
                re.findall(r"\b[A-Z][A-Za-z]{3,}\b", r["text"].partition("\n")[2])
                if term not in {"After", "More", "According", "Following", "November", "December", "October"})
        if key not in EXTRAS:
            common = Counter()
            for title in {r["text"].split("\n")[0].split(" · ")[-1] for r in rows}:
                common.update(re.findall(r"[가-힣A-Za-z]{3,15}", title))
            keywords.update(t for t in common if len(t) >= 4 and not t.endswith(("한다","된다","했다","추진","확대","지원")))
        config["researchers"].append(dict(id=i, name=name, type="hybrid", enabled=True,
            keywords=sorted(keywords), groupId={"prices":3, "brief":4}.get(key,2 if key in EXTRAS else 5 if key.startswith("prior_") else 1),
            description=f"{name} · {min(r['day'] for r in rows)} ~ {max(r['day'] for r in rows)} · {words}",
            config=dict(datasetId=b["id"], topK=5 if key in SECTORS else 4, minScore=.55, perDoc=1, identifierSearch=False)))
    config["researchers"].append(dict(id=len(CATALOG)+1, name="보도 원문 통합 검색", groupId=1, type="documents",
        description="국내 분야명이 없는 질문에 대해 기사와 발표 원문에서 문장을 찾는다.", keywords=[], enabled=True, config=dict(topK=8)))
    result = p.run(f"""UPDATE dc_workspace SET config={install.obj(config)},revision=revision+1
        WHERE id=1 AND revision=2 AND NOT EXISTS (SELECT FROM dc_graph_pointer WHERE active_revision IS NOT NULL)
        RETURNING revision""")
    if result != "3":
        raise ValueError("Workspace changed")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("action", choices=["recent","prior","create","stage","status","publish","policy","standalone"])
    ap.add_argument("folder", type=Path)
    ap.add_argument("--project", default=SLUG)
    args = ap.parse_args()
    base = args.folder
    folder = base / "data"
    folder.mkdir(exist_ok=True, parents=True)
    if args.action in ("recent", "prior"):
        return domestic(base / "archive", folder, args.action == "recent")
    if args.project == "commonsense-ko":
        raise ValueError("Use a separate edition")
    p = project(args.project)
    if args.action == "status":
        for row in p.status():
            print(*row.values())
        return
    if args.action == "policy":
        return p.policy(base / "graph.json")
    if args.action == "standalone":
        if args.project == SLUG or not all((folder / (key + ".jsonl")).is_file() for key in CATALOG):
            raise ValueError("Supply a separate --project ID and all data files")
        p.create()
        p.check(standalone=True)
        install.EXTRA.update(CATALOG)
        return p.index(folder, CATALOG)
    if args.action == "create":
        if not any(folder.glob("*.jsonl")):
            raise ValueError("No data")
        p.create()
    config = p.check()
    existing = p.uploads()
    for key,(title,_,license_name) in CATALOG.items():
        path = folder / (key + ".jsonl")
        if path.exists() or args.action == "publish":
            p.enqueue(key, title, license_name, path, existing)
    if args.action == "publish":
        # Keep the complete passage and its qualifications in the lexical index.
        install.EXTRA.update(CATALOG)
        p.index(folder, CATALOG)
        publish(p, folder, config)


if __name__ == "__main__":
    main()
