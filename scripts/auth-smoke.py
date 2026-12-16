import argparse
from http.client import HTTPConnection, HTTPSConnection
from http.cookies import SimpleCookie
import json
import os
import secrets
import time
from urllib.parse import urlsplit


class Client:
    def __init__(self, base):
        self.url = urlsplit(base)
        self.secure = self.url.scheme == "https"
        if not self.secure and not (
            self.url.scheme == "http" and self.url.hostname in ("localhost", "127.0.0.1", "::1")
        ):
            raise ValueError("Use an HTTPS or loopback HTTP origin")
        if self.url.username or self.url.password or self.url.path or self.url.query or self.url.fragment:
            raise ValueError("Supply an origin without a path or credentials")
        self.origin = base
        self.cookie = ""

    def call(self, method, path, status, body=None, *, origin=None, bearer=None, remember=True):
        connect = HTTPSConnection if self.secure else HTTPConnection
        connection = connect(self.url.hostname, self.url.port, timeout=15)
        headers = {"Cookie": self.cookie} if self.cookie else {}
        if origin is not None:
            headers["Origin"] = origin
        if bearer is not None:
            headers["Authorization"] = "Bearer " + bearer
        if body is not None:
            headers["Content-Type"] = "application/json"
            body = json.dumps(body)
        try:
            connection.request(method, path, body, headers)
            response = connection.getresponse()
            assert response.status == status, f"{method} {path}: expected {status}, received {response.status}"
            if path.startswith("/api/"):
                assert response.getheader("Cache-Control") == "no-store"
            cookie = SimpleCookie(response.getheader("Set-Cookie", ""))
            if cookie and remember:
                name = "__Host-dc_session" if self.secure else "dc_session"
                session = cookie[name]
                assert bool(session["secure"]) == self.secure
                if session.value:
                    assert session["httponly"] and session["samesite"].lower() == "strict"
                    assert session["path"] == "/" and not session["domain"]
                self.cookie = f"{name}={session.value}" if session.value else ""
            return response.read()
        finally:
            connection.close()


def check_membership(owner, credentials, key):
    base = owner.origin
    participant = Client(base)
    login = {"email": os.environ["DC_MEMBER_SMOKE_EMAIL"], "password": os.environ["DC_MEMBER_SMOKE_PASSWORD"]}
    assert credentials["email"].lower() != login["email"].lower()
    participant.call("POST", "/api/auth/login", 200, login, origin=base)
    catalog = "/api/project-catalog"
    project = "members-" + secrets.token_hex(6)
    path = f"{catalog}/{project}"
    members = path + "/members"
    target = {"email": " " + login["email"].upper() + " "}
    email = login["email"].lower()

    def entries(client):
        return {p["id"]: p["isOwner"] for p in json.loads(client.call("GET", catalog, 200))}

    def create(client):
        client.call("POST", catalog, 202, {"id": project, "name": project}, origin=base)
        for _ in range(120):
            if project in json.loads(client.call("GET", "/api/projects", 200)):
                return
            time.sleep(0.5)
        raise AssertionError("Project never became ready")

    def remove(client):
        client.call("DELETE", path, 202, origin=base)
        for _ in range(120):
            if project not in entries(client):
                return
            time.sleep(0.5)
        raise AssertionError("Project deletion did not finish")

    def denied():
        assert project not in entries(participant)
        assert project not in json.loads(participant.call("GET", "/api/projects", 200))
        for route in (f"/projects/{project}/api/admin/status", f"/projects/{project}/api/admin/ai-server",
                      f"/api/projects/{project}/settings", f"/api/projects/{project}/graph", members):
            participant.call("GET", route, 404)
        for prefix in ("/projects", "/api/projects"):
            participant.call("POST", f"{prefix}/{project}/mcp", 404, {}, origin=base)

    before = entries(participant)
    create(owner)
    assert entries(owner)[project]
    assert project in json.loads(Client(base).call("GET", "/api/projects", 200, bearer=key))
    denied()
    owner.call("POST", members, 403, target)
    owner.call("POST", members, 409, {"email": credentials["email"]}, origin=base)
    owner.call("POST", members, 409, {"email": project + "@example.invalid"}, origin=base)
    assert json.loads(owner.call("POST", members, 200, target, origin=base)) == [email]
    owner.call("POST", members, 409, target, origin=base)
    assert entries(participant) == {**before, project: False}
    participant.call("POST", "/api/auth/logout", 204, origin=base)
    participant.call("POST", "/api/auth/login", 200, login, origin=base)
    assert entries(participant) == {**before, project: False}
    assert project in json.loads(participant.call("GET", "/api/projects", 200))
    participant.call("GET", f"/projects/{project}/api/admin/status", 200)
    participant.call("GET", f"/api/projects/{project}/settings", 200)
    participant.call("GET", members, 404)
    participant.call("POST", members, 404, target, origin=base)
    participant.call("DELETE", members, 404, target, origin=base)
    participant.call("DELETE", path, 404, origin=base)
    tokens = f"/api/projects/{project}/integration-tokens"
    status = f"/api/integrations/v1/projects/{project}/status"
    grant = {"kind": "query", "name": "membership", "days": 1}
    participant.call("POST", tokens, 403, grant, origin=base)
    participant.call("GET", tokens, 403)
    owner.call("POST", tokens, 403, {**grant, "kind": "manage"}, origin=base)
    owner.call("POST", tokens, 403, grant)
    issued = json.loads(owner.call("POST", tokens, 201, grant, origin=base))
    assert issued["token"].encode() not in owner.call("GET", tokens, 200)
    Client(base).call("GET", status, 200, bearer=issued["token"])
    participant.call("DELETE", tokens + "/" + issued["id"], 404, origin=base)
    owner.call("DELETE", tokens + "/" + issued["id"], 204, origin=base)
    Client(base).call("GET", status, 401, bearer=issued["token"])
    prior = json.loads(owner.call("POST", tokens, 201, grant, origin=base))["token"]
    generation = json.loads(Client(base).call("GET", status, 200, bearer=prior))["generation"]
    assert json.loads(owner.call("GET", members, 200)) == [email]
    assert json.loads(owner.call("DELETE", members, 200, target, origin=base)) == []
    denied()
    owner.call("POST", members, 200, target, origin=base)
    remove(owner)
    create(participant)
    assert entries(participant)[project] and project not in entries(owner)
    assert json.loads(participant.call("GET", members, 200)) == []
    Client(base).call("GET", status, 401, bearer=prior)
    current = json.loads(participant.call("POST", tokens, 201, grant, origin=base))["token"]
    assert json.loads(Client(base).call("GET", status, 200, bearer=current))["generation"] != generation
    remove(participant)
    participant.call("POST", "/api/auth/logout", 204, origin=base)
    print("project membership smoke passed")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("origin")
    parser.add_argument("--project", default="default")
    parser.add_argument("--change-password", action="store_true", help="Use with a disposable test account")
    parser.add_argument("--members", action="store_true", help="Exercise sharing on a disposable project with a second account")
    parser.add_argument("--bundles", action="store_true", help="Publish a test bundle in a new disposable integration project")
    args = parser.parse_args()
    base = args.origin.rstrip("/")
    email = os.environ["DC_AUTH_SMOKE_EMAIL"]
    password = os.environ["DC_AUTH_SMOKE_PASSWORD"]
    key = os.environ["DC_HTTP_API_KEY"]
    session_path = "/api/auth/session"
    login_path = "/api/auth/login"
    logout_path = "/api/auth/logout"
    pass_path = "/api/auth/password"
    changed = secrets.token_urlsafe(30)
    login = {"email": email, "password": password}
    current = Client(base)
    other = Client(base)

    current.call("GET", "/health", 200)
    current.call("GET", f"/projects/{args.project}", 200)
    assert b"/assets/workspace.js" not in current.call("GET", "/compact", 200)
    for private_path in (session_path, "/api/projects", "/api/project-catalog",
                         f"/projects/{args.project}/api/admin/status"):
        current.call("GET", private_path, 401)
    current.call("POST", login_path, 403, login)
    current.call("POST", login_path, 403, login, origin="https://other.invalid")
    wrong_scheme = base.replace("https:", "http:") if current.secure else base.replace("http:", "https:")
    current.call("POST", login_path, 403, login, origin=wrong_scheme)
    current.call("POST", login_path, 401, {**login, "password": "incorrect-password"}, origin=base)
    assert not current.cookie
    assert json.loads(current.call("POST", login_path, 200, login, origin=base))["email"] == email
    assert current.cookie
    assert json.loads(current.call("GET", session_path, 200))["email"] == email
    current.call("GET", "/api/project-catalog", 200)
    assert b"/assets/workspace.js" in current.call("GET", "/compact", 200)
    current.call("POST", logout_path, 403)
    current.call("POST", "/api/project-catalog", 403, {}, origin="https://other.invalid")

    rpc = {"jsonrpc": "2.0", "id": 1, "method": "initialize",
           "params": {"protocolVersion": "2025-11-25", "capabilities": {},
                      "clientInfo": {"name": "auth-smoke", "version": "1"}}}
    for prefix in ("/api/projects", "/projects"):
        mcp = f"{prefix}/{args.project}/mcp"
        other.call("POST", mcp, 401, rpc)
        other.call("POST", mcp, 401, rpc, bearer="incorrect-key")
        result = json.loads(other.call("POST", mcp, 200, rpc, bearer=key))
        assert "result" in result and result["id"] == 1
    other.call("GET", "/api/project-catalog", 401, bearer=key)

    if args.change_password:
        other.call("POST", login_path, 200, login, origin=base)
        current.call("POST", pass_path, 204, {"currentPassword": password, "newPassword": changed}, origin=base)
        other.call("GET", session_path, 401)
        current.call("POST", login_path, 401, login, origin=base)
        new_login = {**login, "password": changed}
        current.call("POST", login_path, 200, new_login, origin=base)
        current.call("POST", pass_path, 204, {"currentPassword": changed, "newPassword": password}, origin=base)
        current.call("POST", login_path, 200, login, origin=base)

    if args.members:
        check_membership(current, login, key)

    if args.bundles:
        from probe_bundles import check_bundles
        check_bundles(current)

    old_cookie = current.cookie
    current.call("POST", logout_path, 204, origin=base)
    current.cookie = old_cookie
    current.call("GET", session_path, 401)
    print("auth smoke passed over " + current.url.scheme)


if __name__ == "__main__":
    main()
