"""Exercise the Windows binary and a disposable, loopback-only PostgreSQL 17."""
import argparse
import concurrent.futures
import hashlib
import json
import math
import os
from pathlib import Path
import secrets
import socket
import subprocess as sp
import time
import urllib.request
import uuid

ROOT = Path(__file__).resolve().parents[2]
EXE = ROOT / "target/release/dualcontextrust.exe"
STATE = ROOT / "target/native-test"


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def wait_for(fn, timeout=15):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        try:
            value = fn()
            if value:
                return value
        except OSError:
            pass
        time.sleep(0.2)
    raise TimeoutError("Readiness check expired")


def digest():
    return hashlib.sha256(EXE.read_bytes()).hexdigest()


def main(args):
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    STATE.mkdir(parents=True, exist_ok=True)
    assert (ROOT / "web/dist/index.html").is_file()
    signature = digest()
    name = "dc-native-test-" + secrets.token_hex(6)
    run = STATE / name
    run.mkdir()
    web, tcp = port(), port()
    assert web != tcp
    base = f"http://127.0.0.1:{web}"
    address = f"127.0.0.1:{tcp}"
    env = {k: v for k, v in os.environ.items() if not k.startswith(("PG", "DC_", "POSTGRES_"))}
    env.update(DC_PG_HOST="127.0.0.1", DC_PG_ADMIN_PASSWORD=secrets.token_hex(32),
               DC_PROJECT_KEY=secrets.token_hex(32), DC_HTTP_API_KEY=secrets.token_hex(32),
               DC_RUVENT_TOKEN=secrets.token_hex(32), DC_LEDGER_LISTEN=address,
               DC_RUVENT_ADDR=address, DC_LISTEN=f"127.0.0.1:{web}",
               DC_CATALOG_DATABASE="dualcontext_control", DC_PROJECTS="default,contracttest",
               DC_DEFAULT_PROJECT="default", DC_WEB_ROOT=str(ROOT/"web/dist"),
               DC_CONTRACT_TEST_ISOLATED="true", DC_PROJECT_ACTIVE_RUNS="1",
               POSTGRES_INITDB_ARGS="--encoding=UTF8")
    env["POSTGRES_PASSWORD"] = env["DC_PG_ADMIN_PASSWORD"]
    children = {}
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def cmd(*parts):
        return sp.check_output(parts, cwd=ROOT, env=env, encoding="utf8").strip()

    def start(role):
        with (run / (role + ".log")).open("ab") as log:
            children[role] = sp.Popen([EXE, role], cwd=run, env=env, stdout=log, stderr=log,
                                      creationflags=sp.CREATE_NO_WINDOW)

    def stop(role):
        child = children.pop(role)
        if child.poll() is None:
            child.kill()
        child.wait(timeout=10)

    def request(path, body=None, key=None):
        headers = {"Authorization": "Bearer " + env["DC_HTTP_API_KEY"],
                   "Content-Type": "application/json"}
        if key:
            headers["X-DualContext-Invocation"] = key
        payload = json.dumps(body).encode() if body else None
        with opener.open(urllib.request.Request(base + path, payload, headers), timeout=75) as r:
            return json.loads(r.read() or "null")

    def db(sql):
        return cmd("docker", "exec", "-u", "postgres", cid, "psql", "-XAtq", "-v",
                   "ON_ERROR_STOP=1", "-d", "dc_rust_default", "-c", sql)

    def listening():
        with socket.create_connection(("127.0.0.1", tcp), 1):
            return True

    cid = cmd("docker", "run", "--rm", "-d", "--name", name,
              "--tmpfs", "/var/lib/postgresql/data", "-e", "POSTGRES_PASSWORD",
              "-e", "POSTGRES_INITDB_ARGS", "-p", "127.0.0.1::5432", args.image,
              *(["postgres", "-c", "shared_preload_libraries=pg_stat_statements"] if args.measure or args.io else []))
    try:
        env["DC_PG_PORT"] = cmd("docker", "port", cid, "5432/tcp").split(":")[-1]
        wait_for(lambda: sp.call(["docker", "exec", cid, "pg_isready", "-h", "127.0.0.1",
                                  "-U", "postgres"], stdout=sp.DEVNULL) == 0, 60)
        cmd("docker", "exec", "-u", "postgres", cid, "createdb", "dualcontext_control")
        cmd(EXE, "provision")
        cmd(EXE, "provision")
        if args.io:
            from test_io import exercise
            db("CREATE EXTENSION IF NOT EXISTS pg_stat_statements")
            exercise(EXE, run, env, base, start, stop, request, db, wait_for)
            return  # This focused test must not issue a deployment receipt.
        sp.run(["cargo", "test", "--locked", "--offline", "--quiet", "workflow_contract_with_postgres",
                "--", "--ignored"], cwd=ROOT, env=env, check=True)
        if args.long_stream:
            sp.run(["cargo", "test", "--locked", "--offline", "--quiet", "model_stream_with_postgres",
                    "--", "--ignored"], cwd=ROOT, env=dict(env, DC_MODEL_CONCURRENCY="1"), check=True)
        if args.measure:
            env["DC_PROJECT_ACTIVE_RUNS"] = "16"
            db("CREATE EXTENSION IF NOT EXISTS pg_stat_statements")
        start("ledger")
        wait_for(listening)
        start("serve")
        wait_for(lambda: request("/health")["status"] == "ok")
        assert "default" in request("/api/projects")
        api = "/api/projects/default/"
        docs = ["한\nThe active release is v3.",
                "| Version | Upload capacity |\n| --- | --- |\n| v2 | 32 MiB |\n| v3 | 64 MiB |"]
        for i, text in enumerate(docs):
            request(api + "documents", dict(id=f"upload_{i}", title="Upload reference",
                                            revision="r1", origin=f"urn:test:{i}", text=text))
        query = dict(query="What is the current production file upload limit?", effort="light", size="small")
        key = str(uuid.uuid4())
        with concurrent.futures.ThreadPoolExecutor(1) as pool:
            started = time.monotonic()
            pending = pool.submit(request, api + "augment", query, key)
            rid = wait_for(lambda: db(f"""SELECT i.run_id FROM dc_run_invocations i
                JOIN dc_entry_outbox o ON o.run_id=i.run_id
                WHERE i.key='{key}' AND o.published_at IS NOT NULL"""))
            assert str(uuid.UUID(rid)) == rid and not pending.done()
            stop("ledger")
            start("ledger")
            wait_for(listening)
            start("worker")
            result = pending.result(timeout=65)
            assert "64 MiB" in result["context"] and "32 MiB" not in result["context"]
            assert db(f"SELECT count(*) FROM dc_runs WHERE id='{rid}' AND run_phase='finished' AND failure IS NULL") == "1"
            assert db("SELECT count(*) FROM dc_runs") == "1"
            print(f"Ruvent memory loss: {rid}, same run recovered in {time.monotonic()-started:.1f}s")
        rpc = request(api + "mcp", dict(jsonrpc="2.0", id=4, method="tools/call",
                      params=dict(name="augment_context", arguments=query)))
        assert "64 MiB" in rpc["result"]["content"][0]["text"]
        if args.measure:
            def sample(_):
                before = time.perf_counter()
                response = request(api + "augment", query, str(uuid.uuid4()))
                assert "64 MiB" in response["context"]
                return (time.perf_counter() - before) * 1000

            stats = []
            for width, count in [(1, 24), (8, 64), (8, 64), (1, 24)]:
                with concurrent.futures.ThreadPoolExecutor(width) as workers:
                    list(workers.map(sample, range(width)))
                    db("SELECT pg_stat_statements_reset()")
                    start_at = time.perf_counter()
                    times = sorted(workers.map(sample, range(count)))
                    elapsed = time.perf_counter() - start_at
                row = db("""SELECT coalesce(sum(calls) FILTER (WHERE query LIKE 'SELECT CASE WHEN run_phase%'),0),
                          sum(calls) FROM pg_stat_statements WHERE dbid=(SELECT oid FROM pg_database
                          WHERE datname=current_database())""")
                reads, calls = map(int, row.split("|"))
                stats.append(dict(concurrency=width, count=count, p50=round(times[count//2-1], 2),
                                  p95=round(times[math.ceil(count*.95)-1], 2), rps=round(count/elapsed, 2),
                                  resultReads=reads, sqlCalls=calls))
                print(stats[-1], flush=True)
            (run / "metrics.json").write_text(json.dumps(dict(sha256=signature, rounds=stats)), encoding="utf8")
        # Replays must share one durable run, including multiple live waiters.
        duplicate = str(uuid.uuid4())
        previous = int(db("SELECT count(*) FROM dc_runs"))
        with concurrent.futures.ThreadPoolExecutor(4) as clients:
            replies = list(clients.map(lambda _: request(api + "augment", query, duplicate), range(4)))
        assert all("64 MiB" in reply["context"] for reply in replies)
        assert "64 MiB" in request(api + "augment", query, duplicate)["context"]
        assert int(db("SELECT count(*) FROM dc_runs")) == previous + 1
        assert db(f"""SELECT count(*) FROM dc_run_invocations i JOIN dc_runs r ON i.run_id=r.id
                 WHERE i.key='{duplicate}' AND r.failure IS NULL AND r.run_phase='finished'""") == "1"
        print("Concurrent duplicate invocation: four waiters and one replay, one completed run")
        assert not (run / "journal").exists() and all(c.poll() is None for c in children.values())
        assert signature == digest()
        print("Native HTTP, MCP, worker, restart OK", base, name, flush=True)
        if args.chrome:
            # Hold a run open for the browser, then cancel it through the normal API.
            stop("worker")
            password = secrets.token_hex(24)
            sp.run([EXE, "account", "set-password", "test@example.invalid"], input=password,
                   encoding="utf8", env=env, cwd=run, check=True)
            sp.run(["node", ROOT / "web/tests/run-events.cjs", base, name], cwd=ROOT,
                   env=dict(os.environ, DC_TEST_PASSWORD=password), check=True, timeout=90)
            start("worker")
        if args.hold:
            wait_for(lambda: (run / "finish").exists(), 900)
    finally:
        for role in list(reversed(children)):
            stop(role)
        cmd("docker", "stop", "-t", "30", cid)
    (STATE / "passed.json").write_text(json.dumps(dict(sha256=signature, run=name,
        ruventRestart=True, testedAt=time.time())), encoding="utf8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", required=True, help="PostgreSQL 17 image with vector and textsearch_ko")
    parser.add_argument("--chrome", action="store_true", help="Verify live UI notifications with Chrome")
    parser.add_argument("--hold", action="store_true", help="Keep UI open until a finish file appears")
    parser.add_argument("--io", action="store_true", help="Only run the isolated IO regression suite")
    parser.add_argument("--long-stream", action="store_true", help="Verify a 150 second model lease")
    parser.add_argument("--measure", action="store_true", help="Measure latency and database calls on disposable data")
    main(parser.parse_args())
