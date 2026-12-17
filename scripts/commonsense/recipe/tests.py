"""Deterministic source and recipe checks. No requests or database needed."""
from datetime import datetime, timezone
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import build
import changes
import release
import technology
import worker
import refresh
from unittest.mock import Mock

NOW=datetime(2027,1,3,12,tzinfo=timezone.utc)
DAY="2027-01-03"
RECIPE=json.loads((release.HERE/"recipe.json").read_bytes())


class Checks(unittest.TestCase):
    def test_calendar(self):
        self.assertEqual(build.since(DAY,5),"2026-12-30")
        self.assertEqual(build.since("2028-03-01",2),"2028-02-29")

    def test_validation(self):
        build.settings(RECIPE)
        for bad in [0,-1,1000]:
            with self.assertRaises(ValueError):
                build.settings(dict(RECIPE,window_days=bad))

    def test_template_digest(self):
        a=release.graph("commonsense-ko-news261216")
        self.assertEqual(a["revision"],"b412ce7e2aa93925af516800747bebfef645526fce1b8bd04505edc5ceed5001")
        self.assertNotEqual(a["revision"],release.graph("my-next-edition")["revision"])

    def test_portable_kit_includes_worker(self):
        with TemporaryDirectory() as tmp, patch.object(build,"validate",return_value={"datasets":{}}):
            folder=Path(tmp)/"edition"
            folder.mkdir()
            (folder/"recipe.json").write_bytes(b"{}")
            build.pack(folder)
            with ZipFile(folder.with_suffix(".zip")) as z:
                names=set(z.namelist())
                for filename in ("tests.py","worker.py","refresh.py","technology.py","release.py","build.py"):
                    self.assertIn("scripts/commonsense/recipe/"+filename,names)

    def test_exclude_withdrawn_and_future(self):
        def file(d,y=False):
            return [{"upload_time":d,"upload_time_iso_8601":d+"T02:00:00Z",
                     "yanked":y,"filename":"pkg.whl","packagetype":"bdist_wheel","requires_python":">=3.11"}]
        with patch.object(technology,"get",return_value={"releases":{
            "1.9":file("2026-12-29"),"1.10":file(DAY),"1.11":file(DAY,True),
            "2.0rc1":file(DAY),"2.0":file("2027-01-04")}}):
            row=technology.package("testpkg",RECIPE,DAY,NOW)
        self.assertEqual(row["version"],"1.10")
        self.assertIn("1.9",row["previous"][0])

    def test_feed_dates(self):
        feed=RECIPE["feeds"][0]
        def xml(dates):
            return ("<rss><channel>"+"".join(f"<item><pubDate>{d}</pubDate><title>Sample</title>"
                    "<link>https://example.org/</link></item>" for d in dates)+"</channel></rss>").encode()
        with patch.object(technology,"get",return_value=xml(["2027-01-04","2027-01-02","2026-09-03"])):
            self.assertEqual([r["day"] for r in technology.feedspec(feed,RECIPE,DAY,NOW)],["2027-01-02"])
        with patch.object(technology,"get",return_value=xml(["2026-12-05"])):
            with self.assertRaises(ValueError):
                technology.feedspec(feed,RECIPE,DAY,NOW)

    def test_price_comparison(self):
        def row(code,points):
            return dict(day=DAY,url=code,text="일별 값 "+points)
        result=list(changes.compare([], [row("rbrted","1일 80.60 / 2일 97.00"),row("rwtcd","1일 78.22")],DAY))
        self.assertEqual(result[0]["day"],"2027-01-01")
        self.assertIn("2.38",result[0]["text"])

    def test_same_day_order(self):
        with TemporaryDirectory() as tmp:
            folder=Path(tmp)
            earlier=folder/"old"
            earlier.mkdir()
            def stamp(path,when):
                (path/"health.json").write_bytes(release.encode({"collected_at":when}))
            stamp(earlier,"2027-01-03T12:00:00+09:00")
            stamp(folder,"2027-01-03T03:10:00Z")
            m=dict(asof=DAY)
            self.assertFalse(refresh.older(earlier,m,folder,m))
            self.assertTrue(refresh.older(folder,m,earlier,m))
            self.assertTrue(refresh.older(earlier,m,folder,dict(asof="2027-01-02")))

    def test_reuse_or_resume(self):
        p=Mock()
        current=dict(id=12,active=71,sha256="old")
        self.assertEqual(refresh.stage(p,None,"news",dict(sha256="old"),current,"job"),71)
        p.run.assert_not_called()
        p.run.return_value="82"
        self.assertEqual(refresh.stage(p,None,"news",dict(sha256="new"),current,"job"),82)
        p.run.assert_called_once()

    def test_copy_only_generated_fields(self):
        meta=dict(group="IT",name="cloud",keywords=["AI"],start="2026-12-01",end="2026-12-16",hits=4)
        old=dict(groups={"IT":1},datasets={"k":meta})
        new=dict(groups={"IT":1},datasets={"k":dict(meta,end=DAY,keywords=["ML"])})
        bound={"k":dict(id=12,name="cloud")}
        config=release.config_for({"ai":{"custom":True}},old,{"cloud":bound["k"]})
        current=config["researchers"][0]
        current.update(enabled=False,keywords=["personal"])
        current["config"]["topK"]=8
        refresh.merge(config,old,new,bound)
        self.assertFalse(current["enabled"])
        self.assertEqual(current["config"]["topK"],8)
        self.assertEqual(current["keywords"],["personal"])
        self.assertIn(DAY,current["description"])
        self.assertEqual(config["ai"],{"custom":True})
        self.assertEqual(config["researchers"][1]["type"],"documents")
        with self.assertRaises(refresh.Conflict):
            refresh.merge(config,old,dict(new,datasets={}),bound)

    def test_refuse_changed_upload(self):
        p=Mock()
        p.run.return_value=json.dumps({"news":{"status":"ready","sha256":"manual"}})
        with self.assertRaises(refresh.Conflict):
            refresh.bindings(p,{"k":{"name":"news","sha256":"original"}},{})

    def test_recover_project_commit(self):
        p=Mock()
        with TemporaryDirectory() as tmp:
            folder=Path(tmp)
            previous=folder/"previous"
            previous.mkdir()
            (previous/"edition.zip").write_bytes(b"old")
            (folder/"edition.zip").write_bytes(b"new")
            p.run.return_value=release.digest(b"new")
            refresh.publish(p,previous/"input",{},folder/"input",{},False)
            p.run.assert_called_once()
            p.run.return_value=release.digest(b"another")
            with self.assertRaises(refresh.Conflict):
                refresh.publish(p,previous/"input",{},folder/"input",{},True)

    def test_archive_paths(self):
        with TemporaryDirectory() as d:
            root=Path(d)
            with ZipFile(root/"edition.zip","w") as z:
                z.writestr("../outside.py","bad")
                z.writestr("data/../../outside.py","bad")
                z.writestr("scripts/commonsense/recipe/worker.py","bad")
            with self.assertRaises(FileNotFoundError):
                worker.unpack(root)
            self.assertFalse((root/"outside.py").exists())
            self.assertFalse((root/"input/scripts").exists())

    def test_reference_expiry(self):
        with TemporaryDirectory() as d:
            root=Path(d)
            old=root/"old.jsonl"
            old.write_bytes(b'{"asof":"2026-01-01"}')
            with self.assertRaises(ValueError):
                build.copy_reference(old,root,DAY,RECIPE)

    def test_revision_lock(self):
        with patch.object(technology,"get",side_effect=[
            {"sha":"b"*40,"lastModified":DAY+"T00:00:00Z","cardData":{"license":"test"}},
            {"text_config":{"hidden_size":8,"num_hidden_layers":3,"max_position_embeddings":4096}}]):
            row=technology.model("test/model",RECIPE,DAY,NOW)
        self.assertIn("/"+"b"*40+"/",row["url"])
        self.assertEqual(row["config"]["max_position_embeddings"],4096)


if __name__=="__main__":
    unittest.main()
