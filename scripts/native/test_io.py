"""Regression checks for a disposable database created by test_runtime.py."""
import http.server
import json
import secrets
import subprocess
import sys
import threading


class Embeddings(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        inputs = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["input"]
        self.server.calls.append(len(inputs))
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        if self.path.startswith("/oversize/"):
            try:
                for _ in range(34):
                    self.wfile.write(b" " * 1048576)
            except OSError:
                pass
            return
        vector = [1, 0, 0] if self.path.startswith("/a/") else [0, 1, 0]
        self.wfile.write(json.dumps({"data": [
            {"index": i, "embedding": vector} for i in range(len(inputs))]}).encode())


def exercise(exe, run, env, base, start, stop, request, db, wait_for):
    import requests

    assert env["DC_CONTRACT_TEST_ISOLATED"] == "true" and env["DC_PG_HOST"] == "127.0.0.1"
    owner = "test@example.invalid"
    password = secrets.token_hex(24)
    env.update(DC_PYTHON=sys.executable, DC_PROJECT_ACTIVE_RUNS="64",
               TOKIO_WORKER_THREADS="2", DC_RUN_TIMEOUT_SECONDS="3")
    subprocess.run([exe, "account", "set-password", owner], input=password, encoding="utf8",
                   env=env, cwd=run, check=True)
    start("serve")
    wait_for(lambda: request("/health")["status"] == "ok")
    admin = base + "/projects/default/api/admin"
    with requests.Session() as client, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Embeddings) as server:
        client.trust_env = False
        client.headers.update(Origin=base)
        client.post(base + "/api/auth/login", json={"email": owner, "password": password},
                    timeout=10).raise_for_status()
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            # Ruvent stays offline. Backlogged sends must not delay expiration.
            for i in range(32):
                client.post(admin + "/augment", json={"query": f"한글 자료 {i}",
                            "effort": "light", "size": "small"}, timeout=5).raise_for_status()
            wait_for(lambda: db("SELECT count(*) FROM dc_runs WHERE failure IS NULL "
                                "AND run_phase='running'") == "0", 7)
            for index, name in enumerate(("a", "a", "b", "oversize", "a")):
                endpoint = dict(baseUrl=f"http://127.0.0.1:{server.server_port}/{name}/v1",
                                model="fixture")
                if index != 1:
                    client.put(admin + "/ai-server", json=dict(embedding=endpoint, chat=endpoint),
                               timeout=5).raise_for_status()
                server.calls.clear()
                reply = client.get(admin + "/runs", params=dict(q="한글 자료", mode="semantic",
                                   pageSize=100), timeout=20)
                if name == "oversize":
                    assert reply.status_code == 503 and "size limit" in reply.text
                else:
                    reply.raise_for_status()
                    assert reply.json()["total"] == 32
                if index == 1:
                    assert not server.calls
                print(name, reply.status_code, server.calls)
            text = ("한글 테스트 문서입니다. 사과 나무에서 사과가 열렸다. " * 200).encode()
            up = client.put(admin + "/dataset-uploads?name=fixture.txt", data=text, timeout=10)
            up.raise_for_status()
            payload = {"name": "검증", "source": {"kind": "upload", "files": [up.json()["file"]["name"]],
                       "uploadId": up.json()["uploadId"]}, "embedding": {"model": "fixture", "dimensions": 3},
                       "chunking": {"method": "token", "maxTokens": 64, "overlapTokens": 0, "minTokens": 1}}
            dataset = client.post(admin + "/datasets", json=payload, timeout=10)
            dataset.raise_for_status()
            url = admin + "/datasets/" + str(dataset.json()["id"]) + "/builds"
            build = client.post(url, json={}, timeout=10)
            build.raise_for_status()
            url += "/" + str(build.json()["id"])
            wait_for(lambda: client.get(url, timeout=5).json()["status"] in ("ready", "failed"), 45)
            result = client.get(url, timeout=5).json()
            assert result["status"] == "ready", result.get("error")
            n = result["counts"]["vectorsStored"]
            assert n > 32
            assert db("SELECT calls,rows FROM pg_stat_statements WHERE query LIKE "
                      "'INSERT INTO public.%embedding_mrl%unnest%'") == f"{(n+31)//32}|{n}"
            print("Dataset rows", n)
        finally:
            server.shutdown()

    db("""INSERT INTO dc_routing_authoring(collection,id,body) VALUES
        ('crawl',1,'{"running":true,"status":"running"}'),('checks',2,'{"status":"running"}')""")
    stop("serve")
    start("serve")
    wait_for(lambda: request("/health")["status"] == "ok")
    assert db("SELECT string_agg(body->>'status',',' ORDER BY collection) "
              "FROM dc_routing_authoring WHERE id IN (1,2)") == "cancelled,error"
