import json
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread
import unittest
import urllib.request

if __package__:
    from .factorial import factorial_spec, improved_spec, select_cases
    from .model_cache import SharedModel
    from .run import HERE, read, validate_spec
else:
    from factorial import factorial_spec, improved_spec, select_cases
    from model_cache import SharedModel
    from run import HERE, read, validate_spec


class FactorialDesign(unittest.TestCase):
    def test_balanced_questions_and_orthogonal_switches(self):
        for variants in range(1, 6):
            corpus = select_cases(variants)
            self.assertEqual(len(set(x["id"] for x in corpus)), 24 * variants)
            self.assertEqual(len(set((x["family"], x["domain"]) for x in corpus)), 24)
        pilot = read(HERE / "pilot.json")
        arms = factorial_spec(pilot)
        validate_spec(arms)
        self.assertEqual(len(arms["arms"]), 16)
        for key, graph in arms["arms"].items():
            p, w, d, e = map(int, key[1::2])
            policy = graph["request"]["nodes"]["strategy"]["body"]
            self.assertEqual(policy["procedure"], bool(p))
            self.assertEqual(policy["writer"] == "active", bool(w))
            self.assertEqual(policy["decompose"], bool(d))
            self.assertEqual(policy["mode"] == "reevaluate", bool(e))
            self.assertEqual(policy["answerPrompt"],
                             pilot["arms"]["citations"]["request"]["nodes"]["strategy"]["body"]["answerPrompt"])
        self.assertEqual(pilot["config"]["writers"][0]["engine"], "template")

    def test_improved_graph_keeps_controls_and_prompts_editable(self):
        pilot = read(HERE / "pilot.json")
        old = factorial_spec(pilot)
        new = improved_spec(pilot)
        validate_spec(new)
        for key, definition in new["arms"].items():
            self.assertIs(definition["request"]["nodes"]["strategy"]["body"].pop("refined"), True)
            self.assertEqual(old["arms"][key], definition)
        cfg = new["config"]
        self.assertEqual(cfg["ai"], old["config"]["ai"])
        self.assertIsNone(cfg["researchers"][0].get("defaultProcedureId"))
        self.assertTrue(all(p["appliesWhen"] for p in cfg["procedures"]))
        self.assertEqual(cfg["groups"][0]["procedureRouterId"], cfg["routers"][1]["id"])
        self.assertIn("explorations", cfg["plan"]["prompts"]["analyze"])
        self.assertIn("targetId", cfg["plan"]["prompts"]["evaluate"])
        self.assertIn("expression", cfg["writers"][0]["prompt"])
        project = HERE.parents[1]
        deployed = read(project / "src/domain/workspace/verified-prompts.json")
        self.assertEqual(deployed, {"writer": cfg["writers"][0]["prompt"],
                                    "evaluate": cfg["plan"]["prompts"]["evaluate"]})
        self.assertEqual(deployed, read(project / "web/assets/refined-prompts.json"))

    def test_concurrent_requests_share_response_and_persist(self):
        requests = []

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                requests.append(body)
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                piece = {"choices": [{"delta": {"content": "answer"}, "finish_reason": "stop"}],
                         "usage": {"prompt_tokens": 2, "completion_tokens": 1}}
                self.wfile.write(b"data: " + json.dumps(piece).encode() + b"\n\ndata: [DONE]\n\n")

            def log_message(self, *args):
                pass

        with TemporaryDirectory() as temp, ThreadingHTTPServer(("127.0.0.1", 0), Handler) as model:
            thread = Thread(target=model.serve_forever, daemon=True)
            thread.start()
            chat = {"baseUrl": f"http://127.0.0.1:{model.server_port}/v1", "model": "test"}
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

            def send(prompt):
                request = {"stream": True, "model": "test", "messages": [{"role": "user", "content": prompt}]}
                with opener.open(proxy.url + "/chat/completions", json.dumps(request).encode(), timeout=10) as res:
                    return res.read()

            try:
                with SharedModel(Path(temp), chat, 2) as proxy, ThreadPoolExecutor(4) as pool:
                    results = list(pool.map(send, ["a", "a", "b", "a"]))
                    self.assertTrue(all(b"answer" in r for r in results))
                    self.assertEqual(len(requests), 2)
                with SharedModel(Path(temp), chat, 2) as proxy:
                    self.assertEqual(send("a"), results[0])
                    self.assertEqual(len(requests), 2)
                paired = Path(temp) / "improved"
                with SharedModel(paired, chat, 2, Path(temp)) as proxy:
                    self.assertEqual(send("a"), results[0])
                    self.assertEqual(len(requests), 2)
                    self.assertTrue(read(next((paired / "cache").glob("*.json")))["paired"])
                    send("changed")
                    self.assertEqual(len(requests), 3)
            finally:
                model.shutdown()
                thread.join()
