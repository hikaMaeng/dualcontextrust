"""Server-side template job. Only the installed recipe is ever executed."""
from datetime import date, datetime
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from zipfile import ZipFile, ZIP_DEFLATED

import release
from release import HERE, install

META={"manifest.json","graph.json","recipe.json","health.json","cases.json"}


def collect(root):
    import build
    day=date.today().isoformat()
    recipe=json.loads((HERE/"recipe.json").read_bytes())
    build.settings(recipe)
    dest=build.harvest(root/"cache",recipe,day)
    output=root/"edition"
    build.assemble(dest,recipe,day,output,"commonsense-ko-r"+datetime.now().strftime("%y%m%d%H%M%S"))
    with ZipFile(root/"edition.zip","x",ZIP_DEFLATED) as z:
        for name in META:
            z.write(output/name,name)
        for p in (output/"data").glob("*.jsonl"):
            z.write(p,"data/"+p.name)


def unpack(root):
    # No extractall, executable files, remote configuration or user-supplied graph.
    folder=root/"input"
    (folder/"data").mkdir(parents=True)
    seen=set()
    with ZipFile(root/"edition.zip") as z:
        if len(z.infolist())>250 or sum(m.file_size for m in z.infolist())>100*1024**2:
            raise ValueError("Archive too large")
        for m in z.infolist():
            name=m.filename
            if name not in META and not re.fullmatch(r"data/[a-z0-9_]{1,64}\.jsonl",name):
                continue
            if name in seen or m.file_size>16*1024**2:
                raise ValueError("Duplicate or oversized file")
            seen.add(name)
            (folder/name).write_bytes(z.read(m))
    manifest=release.validate(folder)
    if date.fromisoformat(manifest["asof"]).isoformat()!=manifest["asof"] or date.fromisoformat(manifest["asof"])>date.today():
        raise ValueError("Future snapshot")
    if len(manifest["datasets"])>90 or manifest["rows"]>30000:
        raise ValueError("Size limit")
    import build
    manifest["groups"]=build.GROUPS
    local=json.loads((HERE/"recipe.json").read_bytes())
    if set(local["required"])-{r["kind"] for r in manifest["datasets"].values()}:
        raise ValueError("Incomplete template")
    for key,d in manifest["datasets"].items():
        if not (d["group"] in build.GROUPS and 1<=d["hits"]<=8 and len(d["keywords"])<=3000
                and all(isinstance(t,str) and len(t)<=100 for t in d["keywords"])
                and 0<len(d["name"])<=120 and len(d["license"])<500):
            raise ValueError("Invalid dataset")
        for row in release.rows(folder/"data"/(key+".jsonl")):
            if not row["url"].startswith(("https://","http://","urn:dualcontext:")):
                raise ValueError("Invalid source")
    return folder,manifest


class Scoped(install.Project):
    """Use only the new project's existing role. Never connect to the admin database."""
    def __init__(self,slug):
        if not re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,30}[a-z0-9])?",slug):
            raise ValueError("Invalid project")
        self.slug=slug
        self.db="dc_rust_"+slug
        if os.environ["PGDATABASE"]!=self.db or os.environ["PGUSER"]!=self.db:
            raise ValueError("Wrong database role")

    def run(self,stmt,catalog=False):
        if catalog:
            raise ValueError("Project role only")
        result=subprocess.run(["psql","-XqAtw","-v","ON_ERROR_STOP=1"],input=stmt.encode("utf8"),
                              capture_output=True,timeout=240,check=True)
        return result.stdout.decode("utf8").strip()

    def check(self,standalone=False):
        rev=int(self.run("SELECT revision FROM dc_workspace WHERE id=1"))
        cfg=json.loads(self.run("SELECT config FROM dc_workspace WHERE id=1"))
        if rev not in (1,2) or cfg["researchers"]:
            raise ValueError("Project already edited")
        if rev==1:
            if not standalone:
                cfg["ai"]["embedding"].update(baseUrl=install.GATEWAY,model=install.MODEL)
                cfg["ai"]["chat"].update(baseUrl=install.GATEWAY,model=CHAT)
            self.run(f"""DO $$ BEGIN
                UPDATE dc_workspace SET config={install.obj(cfg)},revision=2 WHERE id=1 AND revision=1;
                IF NOT FOUND THEN RAISE EXCEPTION 'Changed workspace'; END IF;
                UPDATE dc_graph_pointer SET generation=generation+1,active_revision=NULL
                   WHERE id=1 AND generation=1;
                IF NOT FOUND THEN RAISE EXCEPTION 'Changed graph'; END IF;
                END $$;""")
        return cfg


CHAT=os.environ.get("DC_TEMPLATE_CHAT_MODEL","qwen38-27b")


def install_bound(root,slug,kind,refresh=False):
    try:
        folder,manifest=unpack(root)
        if refresh:
            previous,old=unpack(root/"previous")
            from refresh import older
            if older(previous,old,folder,manifest):
                raise SystemExit(4)
    except Exception as error:
        print("Template validation:",type(error).__name__,file=sys.stderr)
        raise SystemExit(3) from None
    p=Scoped(slug)
    install.GATEWAY=os.environ.get("DC_TEMPLATE_GATEWAY",install.GATEWAY)
    if refresh:
        from refresh import publish, Conflict
        (root/"asof").write_text(manifest["asof"],encoding="utf8")
        try:
            publish(p,previous,old,folder,manifest,kind.endswith("-text"))
        except subprocess.CalledProcessError as error:
            if b"template conflict" in error.stderr:
                raise SystemExit(5) from None
            raise
        except Conflict:
            raise SystemExit(5) from None
        return
    graph=release.graph(slug)
    (folder/"graph.json").write_bytes(release.encode(graph))
    rev=p.run("SELECT revision FROM dc_workspace WHERE id=1")
    if rev=="3":
        current=p.run("SELECT active_revision FROM dc_graph_pointer WHERE id=1")
        if not current:
            release.populate(p,folder,manifest,"policy",3600,CHAT)
        elif current!=graph["revision"]:
            raise ValueError("Project changed during import")
    else:
        release.populate(p,folder,manifest,"standalone" if kind.endswith("-text") else "resume",4800,CHAT)
    (root/"asof").write_text(manifest["asof"],encoding="utf8")


if __name__=="__main__":
    action,directory,project,kind=sys.argv[1:]
    if action=="collect":
        collect(Path(directory))
    elif action in ("install","refresh"):
        install_bound(Path(directory),project,kind,action=="refresh")
    else:
        raise ValueError("Unsupported action")
