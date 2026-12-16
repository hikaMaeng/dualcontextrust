"""Integration contract for scripts/auth-smoke.py --bundles."""
from concurrent.futures import ThreadPoolExecutor
import json
import secrets
import time
from uuid import UUID, uuid4


def check_bundles(owner):
    project = "bundles-" + secrets.token_hex(6)
    catalog = "/api/project-catalog"
    owner.call("POST", catalog, 202, {"id": project, "name": project, "integrationOnly": True},
               origin=owner.origin)
    try:
        for _ in range(120):
            projects = json.loads(owner.call("GET", catalog, 200))
            if any(p["id"] == project and p["state"] == "ready" for p in projects):
                break
            time.sleep(0.5)
        else:
            raise AssertionError("Candidate project not ready")
        exercise(owner, project)
    finally:
        owner.call("DELETE", catalog + "/" + project, 202, origin=owner.origin)


def exercise(owner, project):
    base = f"/api/integrations/v1/projects/{project}"
    settings = f"/api/projects/{project}/settings"
    tokens = f"/api/projects/{project}/integration-tokens"

    def issue(kind):
        payload = {"name": "Smoke " + kind, "kind": kind, "days": 1}
        return json.loads(owner.call("POST", tokens, 201, payload, origin=owner.origin))

    manage, query = issue("manage"), issue("query")

    def call(path, body=None, expected=200, grant=manage):
        client = type(owner)(owner.origin)
        method = "POST" if body is not None else "GET"
        data = client.call(method, base + path, expected, body, bearer=grant["token"])
        return json.loads(data) if expected == 200 else None

    def edit():
        payload = json.loads(owner.call("GET", settings, 200))
        owner.call("PUT", settings, 200, payload, origin=owner.origin)

    initial = call("/status")
    assert initial["protected"] and not initial["published"]
    doc = {"id": "quality", "revision": "v1", "title": "Quality",
           "text": "Quality target is 91 percent.", "origin": "urn:test:quality"}
    guide = {"id": "guide-001", "revision": "1", "title": "주문 취소 규칙",
             "text": "결제 후 24시간 안에는 주문을 취소할 수 있습니다.", "origin": "docs/guide.md"}
    body = {"documents": [doc, guide]}
    call("/bundles/preview", body, 403, query)
    call("/bundles/preview", {"documents": [doc, doc]}, 400)
    call("/bundles/preview", dict(body, ai={}), 400)
    call("/bundles/preview", dict(body, researchers=[{"id": 1, "name": "external", "type": "crawler"}]), 400)
    stale = call("/bundles/preview", body)
    assert stale["revision"] == initial["revision"] == call("/status")["revision"]
    edit()
    call(f"/bundles/{stale['id']}/publish", {"hash": stale["hash"], "requestId": str(uuid4())}, 409)
    assert not call("/status")["published"]

    preview = call("/bundles/preview", body)
    assert len(preview["hash"]) == 64 and UUID(preview["id"]).version == 7
    publish = f"/bundles/{preview['id']}/publish"
    operation = f"/operations/{preview['id']}"
    approval = {"hash": preview["hash"], "requestId": str(uuid4())}
    call(operation, expected=404)
    call(publish, approval, 403, query)
    call(publish, dict(approval, hash="0" * 64), 409)
    with ThreadPoolExecutor(max_workers=2) as pool:
        first, second = list(pool.map(lambda _: call(publish, approval), range(2)))
    assert first == second == call(operation)
    assert first["state"] == "ready" and first["id"] == preview["id"]
    call(operation, expected=403, grant=query)
    call(publish, dict(approval, requestId=str(uuid4())), 409)
    call("/bundles/preview", body, 409)

    active = call("/status", grant=query)
    assert active["published"] and first["revision"] == active["revision"]
    message = {"jsonrpc": "2.0", "id": 12, "method": "tools/call", "params": {
        "name": "augment_context", "arguments": {"query": "Quality target", "effort": "light", "size": "small"}}}
    call("/mcp", message, 403)
    result = call("/mcp", message, grant=query)["result"]
    assert not result.get("isError")
    citations = result["structuredContent"]["citations"]
    assert any(c["document_id"] == "quality" and c["revision"] == "v1" and "91" in c["text"] for c in citations)
    for phrase, coverage in [(guide["title"], "partial"), ("결제 후 24시간", "ok"), ("주문", "ok")]:
        message["params"]["arguments"]["query"] = phrase
        answer = call("/mcp", message, grant=query)["result"]["structuredContent"]
        assert answer["coverage"] == coverage
        assert any(c["document_id"] == guide["id"] and c["revision"] == guide["revision"]
                   and c["text"] == guide["text"] and c["start_byte"] == 0
                   and c["end_byte"] == len(guide["text"].encode()) for c in answer["citations"])
    edit()
    assert call(operation)["state"] == "changed"
    assert not call("/status")["published"]
    owner.call("DELETE", tokens + "/" + query["id"], 204, origin=owner.origin)
    call("/status", expected=401, grant=query)
    print("bundle permissions, revision checks, concurrent idempotency, publication, citations and drift passed")
