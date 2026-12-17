"""Provision an isolated DualContext project with local Docker operator access."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import time
import uuid

from collect import topics

NAME = "온프레미스 일반 상식"
MODEL = "embeddinggemma2:mp"
GATEWAY = "http://host.docker.internal:18180/v1"
EXTRA = {
    "wdi": ("세계은행 국가별 지표", "인구 출산율 고령화 기대수명 성장률 gdp 국내총생산 산림 비율 인터넷이용 인터넷 이용률 전기접근 세계은행 wdi".split(), "CC BY 4.0"),
    "current": ("국내외 주요 발표와 적용 시점", "최저임금 최저시급 시급 기준금리 지구평균기온 지구온난화 기온편차 기후보고서 출생아 출산연령 무역수지 수출입 연휴 설날 추석 인터넷보급률 전력수요 회원국 sdgs".split() + ["평균 기온", "평균기온", "인터넷 이용", "전력 수요", "지속가능발전목표"], "각 기관 발표의 수치와 요약"),
    "practice": ("생활 계산과 현장 사례", "계산 환산 단위 전력량 할인 인상 증감 불량률 물방울 결로 결빙 시간차 시차 저장용량 생산량 수율 혼합 비율 이자 퍼센트 % kwh kw 와트 기가바이트 gib 파일전송 mbps 빨래 습도 금속 얼음 노을 파란 끓는 윤년 utc 평균 원가 병목 재고 상관관계 확률".split(), "직접 작성한 예제"),
}


def sql(value):
    return "convert_from(decode('" + value.encode("utf8").hex() + "','hex'),'UTF8')"


def obj(value):
    return sql(json.dumps(value, ensure_ascii=False)) + "::jsonb"


class Project:
    def __init__(self, slug, container):
        if not re.fullmatch(r"commonsense-ko(?:-[a-z0-9]{1,16})?", slug):
            raise ValueError("Use commonsense-ko or commonsense-ko-<edition>")
        self.slug = slug
        self.db = "dc_rust_" + slug
        self.container = container

    def run(self, stmt, catalog=False):
        args = ["docker", "exec", "-i", "-u", "postgres", self.container,
                "psql", "-XqAt", "-v", "ON_ERROR_STOP=1", "-d", "postgres" if catalog else self.db]
        return subprocess.run(args, input=stmt.encode("utf8"), stdout=subprocess.PIPE,
                              check=True).stdout.decode("utf8").strip()

    def create(self):
        result = self.run(f"""
          INSERT INTO dc_project_registry(id,name,state)
          SELECT '{self.slug}',{sql(NAME)},'starting'
          WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname='{self.db}')
          AND NOT EXISTS (SELECT FROM pg_roles WHERE rolname='{self.db}')
          RETURNING id;""", True)
        if result != self.slug:
            raise RuntimeError("Database or role already exists")
        for _ in range(60):
            state = self.run(f"SELECT state FROM dc_project_registry WHERE id='{self.slug}'", True)
            if state == "ready":
                return
            if state != "starting":
                raise RuntimeError(state)
            time.sleep(1)
        raise TimeoutError(self.slug)

    def check(self, standalone=False):
        entry = self.run(f"""SELECT id FROM dc_project_registry
          WHERE id='{self.slug}' AND state='ready' AND name={sql(NAME)} AND managed AND NOT migrated""", True)
        if entry != self.slug:
            raise ValueError("Expected a managed commonsense project")
        config = json.loads(self.run("SELECT config FROM dc_workspace WHERE id=1"))
        rev = int(self.run("SELECT revision FROM dc_workspace WHERE id=1"))
        if rev == 1 and not config["researchers"]:
            if not standalone:
                for role, model in [("embedding", MODEL), ("chat", "qwen4-35b")]:
                    config["ai"][role].update(baseUrl=GATEWAY, model=model)
            # Keep the default verified graph revision available but use the citation path.
            self.run(f"""BEGIN;
              DO $$ BEGIN
                UPDATE dc_workspace SET config={obj(config)},revision=2 WHERE id=1 AND revision=1;
                IF NOT FOUND THEN RAISE EXCEPTION 'workspace changed'; END IF;
                UPDATE dc_graph_pointer SET generation=generation+1,active_revision=NULL
                  WHERE id=1 AND generation=1;
                IF NOT FOUND THEN RAISE EXCEPTION 'graph changed'; END IF;
              END $$;
              COMMIT;""")
        elif (rev != 2 or config["researchers"] or config["ai"]["embedding"]["baseUrl"] != GATEWAY
              or config["ai"]["embedding"]["model"] != MODEL):
            raise RuntimeError("Refusing to change a published or edited project")
        return config

    @staticmethod
    def records(folder, catalog, full=False):
        records = []
        for key in catalog:
            path = folder / (key + ".jsonl")
            for n, line in enumerate(path.read_text("utf8").splitlines(), 1):
                row = json.loads(line)
                title = row["title"]
                # The legacy citation reader ranks complete sentences of up to 1024 bytes.
                text = row["text"]
                if not full and key not in EXTRA:
                    text = re.split(r"(?<=[.!?])\s+", text, maxsplit=1)[0]
                records.append(dict(id=f"legacy.commonsense.{key}.{n:04}", revision=hashlib.sha256(
                    line.encode("utf8")).hexdigest()[:16], title=title, origin=row["url"],
                    body=title + " · " + text + "\n[" + row["asof"] + " · " + row["credit"] + "]"))
        return records

    def index(self, folder, catalog):
        records = self.records(folder, catalog)
        self.run(f"""BEGIN;
          INSERT INTO dc_imported_documents(id,revision,title,body,origin)
          SELECT * FROM jsonb_to_recordset({obj(records)})
            AS rows(id text,revision text,title text,body text,origin text)
          ON CONFLICT (id) DO NOTHING;
          DO $$ BEGIN
            IF (SELECT count(*) FROM dc_imported_documents) <> {len(records)}
              OR EXISTS (SELECT FROM jsonb_to_recordset({obj([dict(id=r['id'], revision=r['revision']) for r in records])})
                 AS r(id text,revision text) LEFT JOIN dc_imported_documents d USING(id)
                 WHERE d.revision IS DISTINCT FROM r.revision)
            THEN RAISE EXCEPTION 'different local index'; END IF;
          END $$; COMMIT;""")
        print("indexed", len(records))

    def uploads(self):
        return json.loads(self.run("""SELECT coalesce(json_object_agg(d.name,u.sha256),'{}')
          FROM datasets d LEFT JOIN dc_dataset_uploads u ON d.source->>'uploadId'=u.upload_id"""))

    def policy(self, path):
        graph = json.loads(path.read_bytes())
        plan = graph["plan"]
        revision = graph["revision"]
        if (plan["project"] != self.slug or not re.fullmatch("[0-9a-f]{64}", revision)
                or not plan["revision"].endswith("/project-graph/" + revision)):
            raise ValueError("Compile the graph for the target project")
        self.run(f"""BEGIN;
          INSERT INTO dc_graph_revisions(revision,definition,plan)
          VALUES ('{revision}',{obj(graph['definition'])},{obj(plan)});
          DO $$ BEGIN
            UPDATE dc_graph_pointer SET generation=generation+1,active_revision='{revision}'
            WHERE id=1 AND generation=2 AND active_revision IS NULL
              AND (SELECT revision FROM dc_workspace WHERE id=1)=3;
            IF NOT FOUND THEN RAISE EXCEPTION 'project changed'; END IF;
          END $$; COMMIT;""")

    def enqueue(self, key, title, license_name, path, existing):
        raw = path.read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        for line in raw.decode("utf8").splitlines():
            row = json.loads(line)
            if not all(row.get(k) for k in ("title", "text", "url", "credit", "asof")):
                raise ValueError(path)
        if not raw.strip():
            raise ValueError(key)
        if existing.get(title) == digest:
            return
        if title in existing:
            raise ValueError(f"Changed input: {key}. Use a new edition.")
        uid = uuid.uuid4().hex
        source = dict(kind="upload", uploadId=uid, files=[path.name])
        mapping = dict(title="{title}", body="{text}\n[{asof} 수집 · {credit}]", sourceId="{url}",
                       embedText="{title}\n{text}")
        chunking = dict(method="none", maxTokens=2048, minTokens=1, overlapTokens=0)
        embedding = dict(model=MODEL, dimensions=768, mrlDimensions=None, documentPrefix="", queryPrefix="")
        limits = dict(maxFileBytes=104857600, maxChunks=200000, maxFolderFiles=20000)
        self.run(f"""BEGIN;
          INSERT INTO dc_dataset_uploads(upload_id,filename,original_name,format,sha256,bytes)
            VALUES ('{uid}',{sql(path.name)},{sql(path.name)},'jsonl','{digest}',decode('{raw.hex()}','hex'));
          INSERT INTO datasets(name,description,source,mapping,chunking,embedding,limits,license)
            VALUES ({sql(title)},{sql(title + ' · 출처와 수집일은 각 항목에 표기')},{obj(source)},
                    {obj(mapping)},{obj(chunking)},{obj(embedding)},{obj(limits)},{sql(license_name)});
          INSERT INTO dataset_builds(dataset_id,status,snapshot,dc_native)
            SELECT id,'queued',jsonb_build_object('source',source,'mapping',mapping,'chunking',chunking,
              'embedding',embedding,'limits',limits,'tokenizer','Qwen3.5 BPE'),true
            FROM datasets WHERE name={sql(title)};
          COMMIT;""")
        print("queued", key, flush=True)

    def status(self):
        return json.loads(self.run("""SELECT coalesce(json_agg(t),'[]') FROM (
          SELECT d.id,d.name,b.status,b.chunks_made AS chunks,b.vectors_stored AS vectors,
            b.error,b.id=d.active_build_id AS active
          FROM datasets d JOIN dataset_builds b ON d.id=b.dataset_id ORDER BY d.id) t"""))

    def publish(self, config, folder, catalog):
        builds = {r["name"]: r for r in self.status() if r["status"] == "ready" and r["active"]}
        if set(builds) != {v[0] for v in catalog.values()}:
            raise ValueError("Missing or unexpected builds")
        config["groups"] = []
        config["routers"] = []
        for i, name in enumerate(["분야별 상식", "국가 통계", "공식 발표", "생활 응용"], 1):
            config["groups"].append(dict(id=i, name=name, routerId=i))
            config["routers"].append(dict(id=i, name=name + " 키워드",
                stage=dict(steps=[dict(type="keyword", topK=3 if i == 1 else 1, parts=True)])))
        for i, (key, (name, words, _)) in enumerate(catalog.items(), 1):
            path = folder / (key + ".jsonl")
            rows = [json.loads(line) for line in path.read_text("utf8").splitlines()]
            build = builds[name]
            if build["vectors"] != len(rows) or build["chunks"] != len(rows):
                raise ValueError(name)
            group = {"wdi": 2, "current": 3, "practice": 4}.get(key, 1)
            aliases = {
                "civil": ["삼권분립", "삼권 분립", "입법", "행정", "사법"],
                "software": ["머신 러닝", "대규모 언어", "생성 AI", "검색 증강", "벡터 검색"],
                "space": ["일몰", "보름", "달력", "공휴일", "UTC", "KST"],
                "countries": ["한국", "중국", "대만", "북한", "터키", "호주", "네덜란드"],
                "industry": ["병목", "컨베이어", "납품", "납기", "자재"],
                "earth": ["결로", "결빙", "해수", "노을", "건조한"],
                "korea": ["3.1운동", "삼일운동", "한국전쟁", "한글 창제", "한글을 만든"],
                "wdi": ["국내 총생산", "인터넷 이용", "전력 접근", "노인 비중"],
                "stats": ["평균값", "중앙값", "표준편차", "가중평균"],
            }
            keywords = set(words + aliases.get(key, []))
            if group == 1:
                for row in rows:
                    term = row["title"].split(" (")[0]
                    if len(term) >= 2:
                        keywords.update([term, term.replace(" ", "")])
            config["researchers"].append(dict(id=i, name=name, description=name + " · " + ", ".join(words),
                type="hybrid", groupId=group, enabled=True, keywords=sorted(keywords),
                config=dict(datasetId=build["id"], topK=3, perDoc=1, minScore=0.57, identifierSearch=False)))
        config["researchers"].append(dict(id=len(catalog)+1, name="통합 원문 검색",
            description="분야별 키워드와 일치하지 않는 질문을 전체 원문에서 검색",
            type="documents", groupId=1, enabled=True, keywords=[], config=dict(topK=5)))
        result = self.run(f"""UPDATE dc_workspace SET config={obj(config)},revision=revision+1
            WHERE id=1 AND revision=2 AND NOT EXISTS (SELECT FROM dc_graph_pointer WHERE active_revision IS NOT NULL)
            RETURNING revision""")
        if result != "3":
            raise ValueError("Workspace changed")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("action", choices=["create", "stage", "status", "publish", "standalone", "index", "policy"])
    ap.add_argument("--graph", type=Path)
    ap.add_argument("folder", type=Path)
    ap.add_argument("--project", default="commonsense-ko")
    ap.add_argument("--container", default="dualcontextrust-app-1")
    args = ap.parse_args()
    p = Project(args.project, args.container)
    if args.action == "policy":
        p.policy(args.graph or args.folder.parent / "graph.json")
        return
    if args.action == "status":
        for row in p.status():
            print(*row.values())
        return
    catalog = {k: (name, words, "CC BY-SA 4.0") for k, name, words, _ in topics()}
    catalog.update(EXTRA)
    if args.action in ("create", "standalone"):
        if not all((args.folder / (key + ".jsonl")).is_file() for key in catalog):
            raise ValueError("Incomplete snapshot")
        p.create()
    config = p.check(args.action == "standalone")
    if args.action in ("standalone", "index", "publish"):
        p.index(args.folder, catalog)
        if args.action != "publish":
            return
    existing = p.uploads()
    for key, (title, _, license_name) in catalog.items():
        path = args.folder / (key + ".jsonl")
        if path.is_file() or args.action == "publish":
            p.enqueue(key, title, license_name, path, existing)
    if args.action == "publish":
        p.publish(config, args.folder, catalog)


if __name__ == "__main__":
    main()
