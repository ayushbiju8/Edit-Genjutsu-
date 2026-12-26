"""Nine real worker roles share one configurable model request; quota errors fail closed."""
import json, os, pathlib, subprocess, tempfile, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = pathlib.Path(__file__).resolve().parents[1]
PORT = int(os.environ.get("EG_TEST_PORT", "17924"))
BASE = f"http://127.0.0.1:{PORT}"
PLAN = {"title": "One shared planner", "scenes": [
    {"headline": "First", "detail": "Original graphic"},
    {"headline": "Second", "detail": "Original graphic"},
    {"headline": "Third", "detail": "Original graphic"}]}
ROLES = {"Director", "Script", "Assets", "Cut", "Captions", "Motion", "Colour", "Sound", "QA"}
requests = []
status = 200

class Gateway(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        requests.append((self.path, self.headers.get("Authorization"), body))
        payload = json.dumps({"choices":[{"message":{"content":json.dumps(PLAN)}}]}).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)
    def log_message(self, *args): pass

with tempfile.TemporaryDirectory(prefix="eg-shared-model-") as d:
    gateway = ThreadingHTTPServer(("127.0.0.1", 0), Gateway)
    threading.Thread(target=gateway.serve_forever, daemon=True).start()
    env = dict(os.environ, EG_DATA=d, EG_PORT=str(PORT),
               EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",
               EG_LLM_KEY="synthetic-shared-key", EG_LLM_MODEL="free-test-model")
    process = subprocess.Popen([os.environ.get("EG_TEST_BINARY", str(ROOT/"target/debug/edit-genjutsu"))],
                               env=env, stdout=subprocess.DEVNULL)
    token = ""
    def req(path, data=None):
        h = {"X-EG-Token": token, "Content-Type": "application/json"} if data is not None else {}
        with urllib.request.urlopen(urllib.request.Request(BASE+path, None if data is None else json.dumps(data).encode(), h), timeout=15) as r:
            return json.load(r)
    def generate(provider):
        before = req("/api/state")
        seq = before["events"][-1]["seq"] if before["events"] else 0
        req("/api/generate", {"brief": "Three synthetic educational scenes", "provider":provider, "duration":5})
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            s = req("/api/state")
            if not s["running"]:
                return s, [e for e in s["events"] if e["seq"] > seq]
            time.sleep(.1)
        raise AssertionError("generation timed out")
    try:
        for _ in range(100):
            try:
                token = req("/api/session")["token"]
                break
            except OSError: time.sleep(.1)
        assert token
        local, events = generate("local")
        assert requests == [], requests
        assert {e["worker"] for e in events} == ROLES
        assert not any(e["phase"] == "failed" for e in events)
        remote, events = generate("freellm")
        assert len(requests) == 1, f"expected one shared request, got {len(requests)}"
        path, auth, body = requests[0]
        assert path == "/v1/chat/completions" and auth == "Bearer synthetic-shared-key"
        assert body["model"] == "free-test-model"
        assert remote["project"]["title"] == PLAN["title"]
        assert {e["worker"] for e in events} == ROLES
        assert all(e["phase"] != "failed" for e in events)
        assert len(remote["project"]["clips"]) >= 12
        status = 429
        failed, events = generate("freellm")
        assert len(requests) == 2, "failed provider must not retry or switch models"
        assert failed["project"] == remote["project"], "quota failure mutated timeline"
        assert any(e["phase"] == "failed" and "429" in e["message"] for e in events), events
        assert all(e["phase"] != "committed" for e in events), events
        print("PASS local mode zero requests; model mode one shared request for nine workers; 429 preserves edit with no fallback")
    finally:
        process.terminate()
        process.wait(timeout=10)
        gateway.shutdown()
