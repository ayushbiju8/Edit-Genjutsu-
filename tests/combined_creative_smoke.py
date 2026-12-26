"""One bounded model request commits both native headline typography and a true editable data card."""
import json,os,pathlib,subprocess,tempfile,threading,time,urllib.request,urllib.error
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17967"));BASE=f"http://127.0.0.1:{PORT}"
PLAN={"title":"Original laboratory fixture","scenes":[
 {"headline":"A CLEAR COMPARISON","detail":"Synthetic supplied figures","creative":{
 "typography":{"font":"sans","size":96,"weight":900,"align":"left","color":"#fcf1d5","plate":True,"plate_color":"#102030","enter":"rise"},
 "graphic":{"title":"Original comparison","spec":{"kind":"comparison","items":[{"label":"Fixture A","value":35.5},{"label":"Fixture B","value":75}],"subtitle":"Synthetic values only","unit":"%","theme":"ink","anchor_x":.5,"anchor_y":.63,"width":.78,"layer":1,"entry_frames":12,"entry_ease":"linear"}}}},
 {"headline":"One clear message","detail":"Keep it honest"},
 {"headline":"Show the difference","detail":"Original closing"}]}
calls=[]
class Gateway(BaseHTTPRequestHandler):
 def do_POST(self):
  body=json.loads(self.rfile.read(int(self.headers["Content-Length"])));calls.append(body)
  raw=json.dumps({"choices":[{"message":{"content":json.dumps(PLAN)}}]}).encode();self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
 def log_message(self,*args):pass
with tempfile.TemporaryDirectory(prefix="eg-combined-") as d:
 gateway=ThreadingHTTPServer(("127.0.0.1",0),Gateway);threading.Thread(target=gateway.serve_forever,daemon=True).start()
 app=subprocess.Popen([BIN],env=dict(os.environ,EG_PORT=str(PORT),EG_DATA=d,EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="only-local-mock",EG_LLM_MODEL="mock"),stdout=subprocess.DEVNULL)
 token=""
 def req(path,data=None):
  h={"X-EG-Token":token,"Content-Type":"application/json"} if data is not None else {}
  with urllib.request.urlopen(urllib.request.Request(BASE+path,None if data is None else json.dumps(data).encode(),h),timeout=15) as r:return json.load(r)
 try:
  for _ in range(100):
   try:token=req("/api/session")["token"];break
   except OSError:time.sleep(.1)
  req("/api/generate",{"brief":"Original synthetic comparison: Fixture A 35.5%, Fixture B 75%.","duration":5,"provider":"freellm"})
  until=time.monotonic()+30
  while time.monotonic()<until:
   s=req("/api/state")
   if not s["running"]:break
   time.sleep(.1)
  assert not s["running"] and len(calls)==1
  assert not any(e["phase"]=="failed" for e in s["events"]),s["events"][-10:]
  headline=next(c for c in s["project"]["clips"] if c["track"]=="Scenes" and c.get("typography"))
  card=next(c for c in s["project"]["clips"] if c["track"]=="Graphics" and c.get("graphic"))
  assert not headline.get("graphic") and not card.get("typography")
  assert card["graphic"]["items"]==[{"label":"Fixture A","value":35.5},{"label":"Fixture B","value":75.0}]
  for c,role in [(headline,"Script"),(card,"Motion")]:assert any(e["worker"]==role and e["phase"]=="committed" and e["target"]==c["id"] for e in s["events"])
  old=s["project"];bad={**card,"typography":headline["typography"]}
  try:req("/api/edit",{"revision":old["revision"],"command":{"op":"update","clip":bad}});raise AssertionError("conflicting card accepted")
  except urllib.error.HTTPError as e:assert e.code in (400,422),e.read()
  assert req("/api/state")["project"]==old
  print("PASS one director request, separate real styled headline and data card commits, actual worker targets, conflicting clip style rejected atomically")
 finally:app.terminate();app.wait(timeout=10);gateway.shutdown()
