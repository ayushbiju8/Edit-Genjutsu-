"""Actual local native decoder export job API: authorization, ACK window,
exact index/composition, bounded duplicate and source mutation guards.
Uses independent existing synthetic VP8 fixture. No external requests."""
import os,sys,json,time,pathlib,subprocess,urllib.request,urllib.error,threading
os.environ["EG_STRICT_FIXTURE"]="webm25"
import strict_video_timing_browser as fixture
p,pts,raw,origin=fixture.create()
PORT=int(os.environ.get("EG_TEST_PORT","17995"));BASE=f"http://127.0.0.1:{PORT}"
app=subprocess.Popen([fixture.BIN],env=dict(os.environ,EG_DATA=str(fixture.DATA),EG_PORT=str(PORT),EG_OPEN_BROWSER="0"),stdout=(fixture.ROOT/"native-api.log").open("w"),stderr=subprocess.STDOUT)
def get(path):
 return json.load(urllib.request.urlopen(BASE+path,timeout=5))
def req(path,body,token=True,project=True,expected=200):
 h={"content-type":"application/json"}
 if token:h["x-eg-token"]=TOKEN
 if project:h["x-eg-project"]=PROJECT if project is True else project
 r=urllib.request.Request(BASE+path,json.dumps(body).encode(),headers=h,method="POST")
 try:
  with urllib.request.urlopen(r,timeout=40) as res:
   data=res.read();assert res.status==expected,(res.status,data[:200],expected)
   return res.headers,data
 except urllib.error.HTTPError as exc:
  data=exc.read();assert exc.code==expected,(path,exc.code,expected,data[:300]);return exc.headers,data
try:
 for _ in range(120):
  try:s=get("/api/session");break
  except OSError:time.sleep(.1)
 else:raise RuntimeError("native app unavailable")
 TOKEN=s["token"];PROJECT=get("/api/state")["project_id"]
 state=get("/api/state");revision=state["project"]["revision"]
 meta=json.loads(req("/api/export",dict(revision=revision,quality="720p",original_decoder="native"))[1])
 path=f"/api/export/{meta['id']}/original-frame"
 clip=next(c for c in p["clips"] if c["track"]=="Media")
 req0=dict(output_frame=0,composition_frame=0,clip_id=clip["id"],expected_index=0)
 for body,token,project,code in [
  (req0,False,True,403),(req0,True,False,409),(req0,True,"wrong-project",409),
  (dict(req0,output_frame=2,composition_frame=2,expected_index=1),True,True,409),
  (dict(req0,composition_frame=2),True,True,400),
  (dict(req0,clip_id="not-a-clip"),True,True,400),
  (dict(req0,expected_index=1),True,True,400),
  (dict(req0,path="/etc/passwd"),True,True,422)
 ]:req(path,body,token,project,code)
 headers,bmp=req(path,req0);assert bmp.startswith(b"BM") and headers["content-type"]=="image/bmp" and headers["x-eg-source-index"]=="0" and headers["cache-control"]=="no-store"
 req(path,req0,expected=400)
 # Original frame 0 is intentionally repeated at output 1; corrupt a
 # private copy after cache is populated and verify no cached success.
 before=fixture.SRC.stat()
 with fixture.SRC.open("r+b") as f:
  f.seek(-16,2);old=f.read(1);f.seek(-1,1);f.write(bytes([old[0]^1]))
 os.utime(fixture.SRC,ns=(before.st_atime_ns,before.st_mtime_ns))
 after=fixture.SRC.stat();assert before.st_size==after.st_size and before.st_mtime_ns==after.st_mtime_ns
 req(path,dict(req0,output_frame=1,composition_frame=1),expected=400)
 req(f"/api/export/{meta['id']}/abort",{})
 req(path,req0,expected=409)
 assert not list((fixture.DATA/"exports").glob("*.mp4"))
 print("PASS native original API auth, project, window, exact index, unknown fields, duplicate, cached mutation and abort",fixture.ROOT,flush=True)
finally:
 app.terminate();app.wait(timeout=10)
