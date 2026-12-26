"""Test provider contract via local mock gateway and a mock agy CLI. No real account use."""
import os, json, pathlib, tempfile, subprocess, threading, urllib.request, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
ROOT=pathlib.Path(__file__).resolve().parents[1];PORT=17880;BASE=f"http://127.0.0.1:{PORT}"
PLAN={"title":"Mock provider result","scenes":[{"headline":"One","detail":"Start"},{"headline":"Two","detail":"Continue"},{"headline":"Three","detail":"Finish"}]}
requests=[]
class Handler(BaseHTTPRequestHandler):
 def do_POST(self):
  payload=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
  requests.append((self.path,self.headers.get("Authorization"),payload))
  raw=json.dumps({"choices":[{"message":{"content":json.dumps(PLAN)}}]}).encode()
  self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
 def log_message(self,*args):pass
with tempfile.TemporaryDirectory(prefix="eg-provider-") as d:
 root=pathlib.Path(d);gateway=ThreadingHTTPServer(("127.0.0.1",0),Handler)
 t=threading.Thread(target=gateway.serve_forever,daemon=True);t.start()
 mock=root/"agy";mock.write_text("#!/usr/bin/env python3\nimport json\nprint(json.dumps("+repr({"response":json.dumps(PLAN)})+"))\n");mock.chmod(0o700)
 app=subprocess.Popen([os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))],env=dict(os.environ,EG_PORT=str(PORT),EG_DATA=str(root/"data"),EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="mock-key",EG_LLM_MODEL="mock-free",EG_ALLOW_AGY="1",PATH=str(root)+":"+os.environ["PATH"]),stdout=subprocess.DEVNULL)
 try:
  def get(path):return json.load(urllib.request.urlopen(BASE+path))
  for _ in range(60):
   try:token=get("/api/session")["token"];break
   except OSError:time.sleep(.1)
  for provider in ["freellm","antigravity"]:
   req=urllib.request.Request(BASE+"/api/generate",json.dumps({"brief":"Synthetic test","duration":5,"provider":provider}).encode(),{"Content-Type":"application/json","X-EG-Token":token})
   with urllib.request.urlopen(req) as r:assert r.status==200
   for _ in range(150):
    st=get("/api/state")
    if not st["running"]:break
    time.sleep(.1)
   assert not st["running"] and st["project"]["title"]==PLAN["title"],st["events"][-1]
   assert len(st["project"]["clips"])>=12
   print("PASS mock",provider,"provider -> validated plan -> editable project")
  assert requests[0][0]=="/v1/chat/completions" and requests[0][1]=="Bearer mock-key" and requests[0][2]["model"]=="mock-free"
 finally:
  app.terminate();app.wait(timeout=10);gateway.shutdown()
