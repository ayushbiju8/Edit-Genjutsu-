"""API end-to-end test; run after cargo build. No network credentials."""
import json, os, pathlib, subprocess, tempfile, time, urllib.request, urllib.error
ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=17878
BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-smoke-") as tmp:
 env=dict(os.environ,EG_DATA=tmp,EG_PORT=str(PORT))
 app=subprocess.Popen([os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))],env=env,stdout=subprocess.DEVNULL)
 token=""
 def req(path,data=None,content_type="application/json",auth=True):
  headers={}
  if data is not None:
   headers["Content-Type"]=content_type
   if auth:headers["X-EG-Token"]=token
   if isinstance(data,dict):data=json.dumps(data).encode()
  with urllib.request.urlopen(urllib.request.Request(BASE+path,data,headers),timeout=60) as r:return json.load(r)
 def reject(path,data,status):
  try:req(path,data);raise AssertionError("expected rejection")
  except urllib.error.HTTPError as e:assert e.code==status,(e.code,e.read())
 try:
  for attempt in range(50):
   try:token=req("/api/session")["token"];break
   except OSError:time.sleep(.1)
  assert token
  try:req("/api/cancel",{},auth=False);raise AssertionError("missing auth accepted")
  except urllib.error.HTTPError as e:assert e.code==403
  req("/api/generate",{"brief":"Learn a new skill. Practice with purpose. Share the result.","provider":"local","duration":5})
  for _ in range(200):
   state=req("/api/state")
   if not state["running"]:break
   time.sleep(.1)
  assert not state["running"],"job timed out"
  p=state["project"];assert len(p["clips"])>=12
  roles={e["worker"] for e in state["events"]}
  assert roles=={"Director","Script","Assets","Cut","Captions","Motion","Colour","Sound","QA"},roles
  assert not any(e["phase"]=="failed" for e in state["events"]),state["events"][-1]
  quiet=req(f"/api/state?revision={p['revision']}&since={state['events'][-1]['seq']}")
  assert quiet["project"] is None and quiet["events"]==[],quiet
  c=p["clips"][0];c.update(text="Edited")
  reject("/api/edit",{"revision":p["revision"]-1,"command":{"op":"update","clip":c}},409)
  req("/api/edit",{"revision":p["revision"],"command":{"op":"update","clip":c}})
  assert req("/api/state")["project"]["clips"][0]["text"]=="Edited"
  req("/api/history/undo",{});assert req("/api/state")["project"]["clips"][0]["text"]!="Edited"
  req("/api/history/redo",{});assert req("/api/state")["project"]["clips"][0]["text"]=="Edited"
  p=req("/api/state")["project"]
  # use an FFmpeg synthetic fixture to exercise encoder + validation protocol.
  exp=req("/api/export",{"revision":p["revision"],"quality":"720p"})
  frame=pathlib.Path(tmp)/"fixture.jpg"
  subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=purple:s=720x1280","-frames:v","1","-threads","1","-y",str(frame)],check=True)
  reject(f"/api/export/{exp['id']}/finish",{},409)
  try:req(f"/api/export/{exp['id']}/frame/1",frame.read_bytes(),"image/jpeg");raise AssertionError("out-of-order frame accepted")
  except urllib.error.HTTPError as e:assert e.code==409
  for n in range(3):req(f"/api/export/{exp['id']}/frame/{n}",frame.read_bytes(),"image/jpeg")
  assert not list((pathlib.Path(tmp)/"frames").rglob("*.jpg"))
  req(f"/api/export/{exp['id']}/abort",{})
  assert not list((pathlib.Path(tmp)/"frames").iterdir())
  assert not list((pathlib.Path(tmp)/"exports").iterdir())
  exp=req("/api/export",{"revision":p["revision"],"quality":"720p"})
  black=pathlib.Path(tmp)/"black.jpg"
  subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=black:s=720x1280","-frames:v","1","-threads","1","-y",str(black)],check=True)
  for n in range(exp["frames"]):req(f"/api/export/{exp['id']}/frame/{n}",(black if n<60 else frame).read_bytes(),"image/jpeg")
  result=req(f"/api/export/{exp['id']}/finish",{})
  assert result["frames"]==150 and result["width"]==720
  audit=result["quality"]; assert audit["status"]=="sampled" and audit["sampled_frames"]==10,audit
  assert 3<=audit["near_black_frames"]<=5 and audit["low_change_pairs"]>=7,audit
  assert any("Visual audit:" in e["message"] for e in req("/api/state")["events"])
  assert not list((pathlib.Path(tmp)/"frames").iterdir())
  print("PASS: auth, nine workers, revision conflicts, manual edit, undo/redo, frame upload, FFmpeg export, frame-count validation and actual decoded visual audit")
 finally:
  app.terminate();app.wait(timeout=10)
