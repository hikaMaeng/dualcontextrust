"""Offline installer. Only uses local files, Python's standard library and Docker."""
import argparse
from datetime import date
from hashlib import sha256
import json
from pathlib import Path
import re
import sys
import time

HERE=Path(__file__).resolve().parent
sys.path.insert(0,str(HERE.parent))
import install


def rows(path):
    return [json.loads(s) for s in path.read_bytes().splitlines() if s.strip()]


def digest(raw):
    return sha256(raw).hexdigest()


def encode(obj):
    return json.dumps(obj,ensure_ascii=False,separators=(",",":")).encode("utf8")


def graph(slug):
    # The order of keys in this serialized Rust definition and plan is significant.
    definition,plan=json.loads((HERE/"graph-template.json").read_bytes())
    plan["project"]=slug
    revision=digest(encode([definition,plan]))
    plan["revision"]+="/project-graph/"+revision
    return dict(revision=revision,definition=definition,plan=plan)


def slug_check(slug):
    if not re.fullmatch(r"commonsense-ko-r[a-z0-9]{1,15}",slug):
        raise ValueError("Use a new project ID: commonsense-ko-r + 1 to 15 lowercase letters or digits")


def validate(folder):
    manifest=json.loads((folder/"manifest.json").read_bytes())
    slug=manifest["project"]
    slug_check(slug)
    cutoff=manifest["asof"]
    date.fromisoformat(cutoff)
    inputs=manifest["datasets"]
    if manifest["schema"]!=1 or not inputs or len(set(d["name"] for d in inputs.values()))!=len(inputs):
        raise ValueError("Invalid project or repeated dataset name")
    if set(inputs)!={p.stem for p in (folder/"data").glob("*.jsonl")}:
        raise ValueError("Extra or missing data")
    if any(not re.fullmatch(r"[a-z0-9_]+",k) for k in inputs):
        raise ValueError("Invalid key")
    for key,info in inputs.items():
        path=folder/"data"/(key+".jsonl")
        if digest(path.read_bytes())!=info["sha256"]:
            raise ValueError("Digest mismatch "+key)
        records=rows(path)
        if not records or len(records)!=info["rows"]:
            raise ValueError(key)
        if any(not all(r.get(k) for k in ("title","text","url","asof","credit"))
               or date.fromisoformat(r["asof"])>date.fromisoformat(cutoff)
               or r.get("day",cutoff)>cutoff for r in records):
            raise ValueError("Invalid records "+key)
    if sum(x["rows"] for x in inputs.values())!=manifest["rows"]:
        raise ValueError("Count mismatch")
    if {x["group"] for x in inputs.values()}-set(manifest["groups"]):
        raise ValueError("Unknown investigator group")
    for name in ["recipe.json","health.json","graph.json","cases.json"]:
        if digest((folder/name).read_bytes())!=manifest["hashes"][name]:
            raise ValueError("Changed metadata "+name)
    if graph(slug)!=json.loads((folder/"graph.json").read_bytes()):
        raise ValueError("Graph mismatch")
    recipe=json.loads((folder/"recipe.json").read_bytes())
    if set(recipe["required"])-{d["kind"] for d in inputs.values()}:
        raise ValueError("Required collection missing")
    return manifest


def project(slug,day,container="dualcontextrust-app-1"):
    slug_check(slug)
    install.NAME="지식과 기술 동향 · "+day
    return install.Project(slug,container)


def stage(p,folder,inputs):
    existing=p.uploads()
    if set(existing)-{info["name"] for info in inputs.values()}:
        raise ValueError("Unexpected datasets already present")
    for key,d in inputs.items():
        p.enqueue(key,d["name"],d["license"],folder/"data"/(key+".jsonl"),existing)


def retry_failed(p):
    # Keep the failed attempts for inspection. Do not enqueue duplicates or touch active data.
    p.check()
    result=p.run("""BEGIN;
        LOCK TABLE dataset_builds IN SHARE ROW EXCLUSIVE MODE;
        INSERT INTO dataset_builds(dataset_id,status,snapshot,dc_native,dc_resync)
        SELECT d.id,'queued',last.snapshot,true,false FROM datasets d
        CROSS JOIN LATERAL (SELECT status,snapshot,error_code FROM dataset_builds
          WHERE dataset_id=d.id ORDER BY id DESC LIMIT 1) last
        WHERE d.active_build_id IS NULL AND last.status='failed' AND last.error_code='embedding'
          AND (SELECT revision FROM dc_workspace WHERE id=1)=2
          AND NOT EXISTS (SELECT FROM dataset_builds WHERE dataset_id=d.id
            AND status NOT IN ('failed','ready','cancelled')) ORDER BY d.id
        RETURNING dataset_id; COMMIT;""")
    print("retried",len(result.splitlines()),flush=True)


def latest(p):
    return json.loads(p.run("""SELECT coalesce(json_agg(t),'[]') FROM (
        SELECT DISTINCT ON (d.id) d.id,d.name,b.status,b.chunks_made AS chunks,
            b.vectors_stored AS vectors,b.error,b.id=d.active_build_id AS active
        FROM datasets d JOIN dataset_builds b ON d.id=b.dataset_id
        ORDER BY d.id,b.id DESC) t"""))


def ready(p,inputs):
    builds=latest(p)
    if any(b["status"] not in ("failed","cancelled","ready") for b in builds):
        return None
    if any(b["status"] in ("failed","cancelled") or b["error"] for b in builds):
        raise RuntimeError([b["name"] for b in builds if b["error"] or b["status"]!="ready"])
    current={b["name"]:b for b in builds if b["active"] and b["status"]=="ready"}
    if len(current)!=len(inputs):
        return None
    for d in inputs.values():
        b=current[d["name"]]
        if d["rows"]!=b["chunks"] or b["chunks"]!=b["vectors"]:
            raise ValueError("Build count mismatch "+d["name"])
    return current


def config_for(config,manifest,builds):
    config["groups"],config["routers"],config["researchers"]=[],[],[]
    groups=manifest["groups"]
    for i,(name,top) in enumerate(groups.items(),1):
        config["groups"].append(dict(id=i,name=name,routerId=i))
        config["routers"].append(dict(id=i,name=name,stage=dict(steps=[
            dict(type="keyword",topK=top,parts=True)])))
    for i,(key,d) in enumerate(manifest["datasets"].items(),1):
        config["researchers"].append(dict(id=i,name=d["name"],type="hybrid",enabled=True,
            keywords=d["keywords"],groupId=list(groups).index(d["group"])+1,
            description=d["name"]+" · "+d["start"]+" ~ "+d["end"],
            config=dict(datasetId=builds[d["name"]]["id"],topK=d["hits"],minScore=.55,
                        perDoc=1,identifierSearch=False)))
    config["researchers"].append(dict(id=len(config["researchers"])+1,name="통합 원문 검색",groupId=1,
        type="documents",description="분야가 명확하지 않은 질문의 보조 검색",keywords=[],enabled=True,
        config=dict(topK=6)))
    return config


def package_sentences(p):
    # Preserve the raw upload. The full-text reader quotes one sentence at a time.
    return p.run("""UPDATE dc_imported_documents
        SET body=replace(body,'이다. 배포 파일의 Python 버전 조건은','이며 배포 파일의 Python 버전 조건은')
        WHERE id LIKE 'legacy.commonsense.pypi.%'
        AND position('이다. 배포 파일의 Python 버전 조건은' in body)>0
        AND (SELECT revision FROM dc_workspace WHERE id=1)=2 RETURNING id""")


def index(p,folder,inputs):
    # The older installer truncates encyclopaedia entries by default.
    old=install.EXTRA
    try:
        install.EXTRA={**old,**inputs}
        p.index(folder/"data",inputs)
        package_sentences(p)
    finally:
        install.EXTRA=old


def apply(folder,action,container,timeout):
    manifest=validate(folder)
    inputs=manifest["datasets"]
    slug=manifest["project"]
    print(slug, len(inputs),"datasets",manifest["rows"],"records",flush=True)
    if action=="verify":
        return
    p=project(slug,manifest["asof"],container)
    if action=="status":
        for b in latest(p):
            print(b["name"],b["status"],b["vectors"],b["active"])
        return
    if action in ("install","standalone"):
        p.create()
    populate(p,folder,manifest,action,timeout,json.loads((folder/"recipe.json").read_bytes())["chat_model"])


def populate(p,folder,manifest,action,timeout,chat):
    inputs=manifest["datasets"]
    slug=p.slug
    if action=="standalone":
        p.check(standalone=True)
        index(p,folder,inputs)
        return
    if action=="policy":
        if p.uploads()!={d["name"]:d["sha256"] for d in inputs.values()} or not ready(p,inputs):
            raise ValueError("Refusing to activate another edition")
        return p.policy(folder/"graph.json")
    config=p.check()
    stage(p,folder,inputs)
    if action=="resume":
        retry_failed(p)
    if action=="stage":
        return
    deadline=time.monotonic()+timeout
    retries=0
    while True:
        try:
            builds=ready(p,inputs)
            if builds:
                break
        except RuntimeError:
            if retries>=2 or time.monotonic()+20>=deadline:
                raise
            time.sleep(20)
            retry_failed(p)
            retries+=1
        if time.monotonic()>=deadline:
            raise TimeoutError("Worker still building. Run resume on this edition")
        time.sleep(8)
    if p.uploads()!={d["name"]:d["sha256"] for d in inputs.values()}:
        raise ValueError("Upload hash mismatch")
    index(p,folder,inputs)
    config=config_for(config,manifest,builds)
    config["ai"]["chat"]["model"]=chat
    result=p.run(f"""UPDATE dc_workspace SET config={install.obj(config)},revision=revision+1
        WHERE id=1 AND revision=2 AND NOT EXISTS (SELECT FROM dc_graph_pointer WHERE active_revision IS NOT NULL)
        RETURNING revision""")
    if result!="3":
        raise ValueError("Project changed")
    p.policy(folder/"graph.json")
    print("published",slug,len(config["researchers"]),flush=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("action",choices=["verify","status","stage","install","resume","policy","standalone"])
    parser.add_argument("folder",type=Path)
    parser.add_argument("--container",default="dualcontextrust-app-1")
    parser.add_argument("--timeout",type=int,default=3600)
    args=parser.parse_args()
    apply(args.folder,args.action,args.container,args.timeout)
