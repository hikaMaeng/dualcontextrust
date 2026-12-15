"""Loopback, one shared model draw per identical request within a frozen experiment."""
from concurrent.futures import ThreadPoolExecutor, TimeoutError
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import secrets
from threading import Lock, Thread
import time
import urllib.request
from urllib.parse import urlsplit

if __package__:
    from .run import digest, read, save
else:
    from run import digest, read, save


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


class SharedModel:
    def __init__(self, folder, chat, workers, reuse_from=None):
        self.reuse_from = reuse_from
        self.folder = folder
        self.model = chat["model"]
        self.address = chat["baseUrl"].rstrip("/") + "/chat/completions"
        uri = urlsplit(self.address)
        if (uri.scheme not in ("http", "https") or uri.hostname not in ("127.0.0.1", "::1", "localhost")
                or uri.username is not None or uri.query or uri.fragment):
            raise ValueError("expected an uncredentialed loopback endpoint")
        self.pool = ThreadPoolExecutor(workers)
        self.mutex = Lock()
        self.pending = {}
        self.requests = self.fetched = self.retries = 0

    def stats(self):
        return dict(requests=self.requests, fetched=self.fetched, retries=self.retries)

    def _fetch(self, body):
        key = digest([self.address, body])
        file = self.folder / "cache" / (key + ".json")
        if file.exists():
            entry = read(file)
            if entry["request"] != body or entry["address"] != self.address:
                raise ValueError("model cache mismatch")
            return entry["response"]
        if self.reuse_from:
            prior = self.reuse_from / "cache" / file.name
            if prior.exists():
                entry = read(prior)
                if entry["request"] != body or entry["address"] != self.address:
                    raise ValueError("paired model cache mismatch")
                save(file, {**entry, "paired": True})
                return entry["response"]
        headers = {"Content-Type": "application/json"}
        if os.getenv("DC_EXPERIMENT_MODEL_KEY"):
            headers["Authorization"] = "Bearer " + os.environ["DC_EXPERIMENT_MODEL_KEY"]
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
        for attempt in range(4):
            start = time.monotonic()
            req = urllib.request.Request(self.address, data=json.dumps(body).encode(), headers=headers)
            try:
                parts, usage, finish = [], None, None
                with opener.open(req, timeout=120) as response:
                    if response.headers.get_content_type() == "application/json":
                        data = json.load(response)
                        parts = [data["choices"][0]["message"]["content"]]
                        finish = data["choices"][0]["finish_reason"]
                        usage = data.get("usage")
                    else:
                        for line in response:
                            if not line.startswith(b"data:"):
                                continue
                            payload = line[5:].strip()
                            if payload == b"[DONE]":
                                break
                            event = json.loads(payload)
                            if event.get("error"):
                                raise RuntimeError("model stream error")
                            usage = event.get("usage") or usage
                            for choice in event["choices"]:
                                parts.append(choice.get("delta", {}).get("content") or "")
                                finish = choice.get("finish_reason") or finish
                content = "".join(parts)
                if finish != "stop" or not content.strip():
                    raise ValueError(f"empty or incomplete answer: {finish}")
                result = {"choices": [{"delta": {"content": content}, "finish_reason": finish}], "usage": usage}
                save(file, dict(request=body, address=self.address, response=result,
                                elapsed_ms=round(1000 * (time.monotonic() - start)), attempt=attempt+1))
                with self.mutex:
                    self.fetched += 1
                return result
            except Exception as exc:
                with self.mutex:
                    self.retries += 1
                save(self.folder / "failures" / f"{key}-{time.time_ns()}.json",
                     dict(attempt=attempt+1, error=str(exc), request=body))
                if attempt == 3:
                    raise
                time.sleep(2**attempt)

    def _future(self, body):
        if body["model"] != self.model or not body["stream"]:
            raise ValueError("unexpected request")
        key = digest(body)
        with self.mutex:
            self.requests += 1
            if key not in self.pending:
                self.pending[key] = self.pool.submit(self._fetch, body)
            return self.pending[key]

    def __enter__(self):
        cache = self
        prefix = "/" + secrets.token_hex(20)

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_POST(self):
                if self.path != prefix + "/v1/chat/completions":
                    self.send_error(404)
                    return
                length = int(self.headers.get("Content-Length", "0"))
                if not 0 < length <= 4_000_000:
                    self.send_error(400)
                    return
                body = json.loads(self.rfile.read(length))
                future = cache._future(body)
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                try:
                    while True:
                        try:
                            result = future.result(timeout=10)
                            break
                        except TimeoutError:
                            if future.done():
                                result = future.result()
                                break
                            self.wfile.write(b": waiting\n\n")
                            self.wfile.flush()
                except Exception:
                    result = {"error": "model transport failure"}
                self.wfile.write(b"data: " + json.dumps(result).encode() + b"\n\ndata: [DONE]\n\n")

        class LoopbackServer(ThreadingHTTPServer):
            request_queue_size = 64

        self.server = LoopbackServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}{prefix}/v1"
        self.thread = Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        return self

    def __exit__(self, *args):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()
        self.pool.shutdown()
        save(self.folder / f"transport-{time.time_ns()}.json", self.stats())
