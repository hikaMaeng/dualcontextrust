"""Stage native builds without changing active IDs. Publish a verified edition in one transaction."""
import json
import time
from datetime import datetime, timezone
import uuid

import release
from install import Project, obj, sql


class Conflict(Exception):
    """The template inputs have been edited outside this update."""


def older(previous, old, folder, new):
    def stamp(path):
        value = json.loads((path/"health.json").read_bytes()).get("collected_at")
        if not value:
            return ""
        dt = datetime.fromisoformat(value)
        if dt.tzinfo is None:
            raise ValueError("Collection time has no offset")
        return dt.astimezone(timezone.utc).isoformat(timespec="microseconds")
    return (new["asof"], stamp(folder)) < (old["asof"], stamp(previous))


def documents(folder, manifest):
    records = Project.records(folder/"data", manifest["datasets"], full=True)
    for row in records:
        if row["id"].startswith("legacy.commonsense.pypi."):
            row["body"] = row["body"].replace("이다. 배포 파일의 Python 버전 조건은",
                                              "이며 배포 파일의 Python 버전 조건은")
    return records


def datasets(p):
    return json.loads(p.run("""SELECT COALESCE(json_object_agg(name,t),'{}') FROM (
        SELECT d.id,d.name,d.active_build_id AS active,d.source,u.sha256,
               d.mapping,d.chunking,d.embedding,d.limits,b.status,b.snapshot->>'tokenizer' AS tokenizer
        FROM datasets d LEFT JOIN dc_dataset_uploads u ON u.upload_id=d.source->>'uploadId'
        LEFT JOIN dataset_builds b ON b.id=d.active_build_id) t"""))


def bindings(p, old, new):
    live = datasets(p)
    result = {}
    for key, item in old.items():
        current = live.get(item["name"])
        if not current or current["sha256"] != item["sha256"] or current["status"] != "ready":
            raise Conflict(key)
        if key in new and new[key]["name"] != item["name"]:
            raise Conflict(key)
        result[key] = current
    # Optional categories can disappear from a collection window and return later.
    for key in new.keys() - old.keys():
        item = new[key]
        current = live.get(item["name"])
        if current is None:
            sample = next(iter(result.values()))
            p.run(f"""INSERT INTO datasets(name,description,source,mapping,chunking,embedding,limits,license)
                SELECT {sql(item['name'])},{sql(item['name'])},{obj(dict(templateKey=key))},
                    mapping,chunking,embedding,limits,{sql(item['license'])}
                FROM datasets WHERE id={sample['id']}""")
            current = datasets(p)[item["name"]]
        if current["active"] is not None or current["source"].get("templateKey") != key:
            raise Conflict(key)
        result[key] = current
    return result


def stage(p, folder, key, item, current, token):
    # Do not resubmit finished or queued work after a restart.
    dataset = current["id"]
    if current["active"] and current["sha256"] == item["sha256"]:
        return current["active"]
    token += ":"+release.digest(release.encode(current))
    previous = p.run(f"""SELECT b.id FROM dataset_builds b
        JOIN dc_dataset_uploads u ON u.upload_id=b.snapshot#>>'{{source,uploadId}}'
        WHERE dataset_id={dataset} AND b.snapshot->>'templateRefresh'={sql(token)}
        AND u.sha256={sql(item['sha256'])} AND b.status NOT IN ('failed','cancelled')
        AND (b.status<>'ready' OR b.table_name IS NOT NULL) ORDER BY b.id DESC LIMIT 1""")
    if previous:
        return int(previous)
    uid = uuid.uuid4().hex
    name = key+".jsonl"
    raw = (folder/"data"/name).read_bytes()
    snapshot = {k:current[k] for k in ("mapping","chunking","embedding","limits")}
    snapshot.update(source=dict(kind="upload",uploadId=uid,files=[name]),
                    tokenizer=current["tokenizer"] or "Qwen3.5 BPE",templateRefresh=token)
    return int(p.run(f"""BEGIN;
        INSERT INTO dc_dataset_uploads(upload_id,filename,original_name,format,sha256,bytes)
            VALUES ('{uid}',{sql(name)},{sql(name)},'jsonl',{sql(item['sha256'])},decode('{raw.hex()}','hex'));
        INSERT INTO dataset_builds(dataset_id,status,snapshot,dc_native,dc_resync)
            VALUES ({dataset},'queued',{obj(snapshot)},true,true) RETURNING id;
        COMMIT;"""))


def wait(p, ids, items):
    deadline = time.monotonic()+4800
    while True:
        result = json.loads(p.run(f"""SELECT coalesce(json_object_agg(id,t),'{{}}') FROM (
            SELECT id,status,table_name,chunks_made,vectors_stored,error FROM dataset_builds
            WHERE id IN ({','.join(str(i) for i in ids.values())})) t"""))
        for key, number in ids.items():
            row = result.get(str(number))
            if not row or row["status"] in ("failed","cancelled") or row["error"]:
                raise RuntimeError("Build failed: "+key)
            if row["status"] == "ready" and (not row["table_name"] or
                    items[key]["rows"] != row["chunks_made"] or row["chunks_made"] != row["vectors_stored"]):
                raise RuntimeError("Incomplete build: "+key)
        if all(row["status"]=="ready" for row in result.values()):
            return
        if time.monotonic() >= deadline:
            raise TimeoutError("Builds still running")
        time.sleep(4)


def merge(config, old, new, bound):
    """Only replace generated metadata that still matches the last edition."""
    by_name = {d["name"]:d for d in bound.values()}
    defaults = release.config_for({},new,by_name)["researchers"][:-1]
    targets = {r["config"]["datasetId"]:r for r in defaults}
    researchers = config["researchers"]
    next_id = max((r["id"] for r in researchers),default=0)+1
    original = release.config_for({},old,by_name)["researchers"][:-1]
    prior = {r["config"]["datasetId"]:r for r in original}
    for key, item in old["datasets"].items():
        dataset = bound[key]["id"]
        for r in researchers[:]:
            if r.get("config",{}).get("datasetId") != dataset:
                continue
            if dataset not in targets:
                if r != dict(prior[dataset],id=r["id"]):
                    raise Conflict(key)
                researchers.remove(r)
                continue
            if r["name"] == item["name"]:
                if r.get("keywords") == item["keywords"]:
                    r["keywords"] = targets[dataset]["keywords"]
                if r.get("description") == f"{item['name']} · {item['start']} ~ {item['end']}":
                    r["description"] = targets[dataset]["description"]
    for key in new["datasets"].keys() - old["datasets"].keys():
        target = targets[bound[key]["id"]]
        group = next((g for g in config["groups"] if g["name"]==new["datasets"][key]["group"]),None)
        if not group:
            raise Conflict(key)
        target["groupId"] = group["id"]
        target["id"] = next_id
        next_id += 1
        researchers.append(target)
    return config


def activate(new, bound, builds):
    statements = []
    for key, cur in bound.items():
        dataset = cur["id"]
        original = cur["active"] or "NULL"
        # Guard against dataset edits or a concurrent manual rebuild during indexing.
        statements.append(f"""PERFORM 1 FROM datasets d WHERE d.id={dataset}
            AND d.active_build_id IS NOT DISTINCT FROM {original} AND d.name={sql(cur['name'])}
            AND d.source={obj(cur['source'])} AND d.mapping IS NOT DISTINCT FROM {obj(cur['mapping'])}
            AND d.embedding={obj(cur['embedding'])} AND d.chunking={obj(cur['chunking'])}
            AND d.limits={obj(cur['limits'])} FOR UPDATE;
            IF NOT FOUND OR EXISTS (SELECT FROM dataset_builds WHERE dataset_id={dataset}
                 AND status NOT IN ('ready','failed','cancelled')) THEN
                RAISE EXCEPTION 'template conflict'; END IF;""")
        if key not in new:
            statements.append(f"""UPDATE datasets SET previous_build_id=active_build_id,active_build_id=NULL,
                source={obj(dict(templateKey=key))},updated_at=now() WHERE id={dataset};""")
        elif cur["active"] != builds[key]:
            statements.append(f"""UPDATE datasets d SET previous_build_id=d.active_build_id,
                active_build_id=b.id,source=b.snapshot->'source',license={sql(new[key]['license'])},updated_at=now()
                FROM dataset_builds b JOIN dc_dataset_uploads u ON u.upload_id=b.snapshot#>>'{{source,uploadId}}'
                WHERE d.id={dataset} AND b.dataset_id=d.id AND b.id={builds[key]} AND b.status='ready'
                AND b.table_name IS NOT NULL AND u.sha256={sql(new[key]['sha256'])};
                IF NOT FOUND THEN RAISE EXCEPTION 'template conflict'; END IF;""")
        # Use the same in-flight run and previous-build protection as ordinary activation.
        statements.append(f"""PERFORM dc_remove_dataset_table(dataset_id,id) FROM dataset_builds
            WHERE dataset_id={dataset} AND dc_native AND status='ready' AND table_name IS NOT NULL
            AND id NOT IN (SELECT active_build_id FROM datasets WHERE id={dataset} AND active_build_id IS NOT NULL)
            AND id NOT IN (SELECT previous_build_id FROM datasets WHERE id={dataset} AND previous_build_id IS NOT NULL);""")
    return "\n".join(statements)


def replace_documents(previous, current):
    # Match the exact rows installed from the prior ZIP. Leave unrelated imports alone.
    old = []
    for r in previous:
        bodies = [r["body"]]
        # The first CLI edition preserved the original PyPI sentence boundary.
        if r["id"].startswith("legacy.commonsense.pypi."):
            bodies.append(r["body"].replace("이며 배포 파일의 Python 버전 조건은",
                                             "이다. 배포 파일의 Python 버전 조건은"))
        old.append(dict(id=r["id"], revision=r["revision"], title=r["title"], origin=r["origin"],
                        hashes=[release.digest(body.encode("utf8")) for body in bodies]))
    return f"""DELETE FROM dc_imported_documents d USING
        jsonb_to_recordset({obj(old)}) AS r(id text,revision text,title text,origin text,hashes text[])
        WHERE d.id=r.id AND d.revision=r.revision AND d.title=r.title AND d.origin=r.origin
          AND encode(sha256(convert_to(d.body,'UTF8')),'hex')=ANY(r.hashes);
        GET DIAGNOSTICS removed = ROW_COUNT;
        IF removed <> {len(old)} THEN RAISE EXCEPTION 'template conflict'; END IF;
        INSERT INTO dc_imported_documents(id,revision,title,body,origin)
        SELECT * FROM jsonb_to_recordset({obj(current)})
            AS r(id text,revision text,title text,body text,origin text);"""


def publish(p, previous, old, folder, new, text_only):
    before = release.digest((previous.parent/"edition.zip").read_bytes())
    after = release.digest((folder.parent/"edition.zip").read_bytes())
    published = p.run("SELECT digest FROM dc_template_publication WHERE id=1")
    # Recovery after a commit to the project DB but before the catalog acknowledged it.
    if published == after or (not published and before == after):
        return
    if published and published != before:
        raise Conflict("edition changed")
    changes = ""
    if not text_only:
        revision, config = json.loads(p.run("SELECT json_build_array(revision,config) FROM dc_workspace WHERE id=1"))
        items = new["datasets"]
        bound = bindings(p,old["datasets"],items)
        config = merge(config,old,new,bound)
        token = before+":"+after+":"+str(revision)
        ids = {k:stage(p,folder,k,d,bound[k],token) for k,d in items.items()}
        wait(p,ids,items)
        changes = f"""UPDATE dc_workspace SET config={obj(config)},revision=revision+1
            WHERE id=1 AND revision={int(revision)};
            IF NOT FOUND THEN RAISE EXCEPTION 'template conflict'; END IF;"""
        changes += activate(items,bound,ids)
    docs = replace_documents(documents(previous,old),documents(folder,new))
    p.run(f"""BEGIN;
        SELECT pg_advisory_xact_lock(8237129);
        DO $$ DECLARE removed integer; BEGIN
            IF EXISTS (SELECT FROM dc_template_publication WHERE id=1 AND digest<>{sql(before)})
                THEN RAISE EXCEPTION 'template conflict'; END IF;
            {changes}
            {docs}
            INSERT INTO dc_template_publication(id,digest,collected) VALUES (1,{sql(after)},{sql(new['asof'])})
              ON CONFLICT(id) DO UPDATE SET digest=excluded.digest,collected=excluded.collected;
        END $$;
        COMMIT;""")
