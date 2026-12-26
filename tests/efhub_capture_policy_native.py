"""Native explicit browser capture policy: synthetic installed helpers, no web."""
import json,os,pathlib,subprocess,tempfile,time,urllib.error,urllib.request,uuid
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ["EG_TEST_BINARY"];PORT=os.environ.get("EG_TEST_PORT","17983");BASE=f"http://127.0.0.1:{PORT}"
dataset=json.loads((ROOT/"tests/fixtures/sports_synthetic.json").read_text())
dataset["cards"]=dataset["cards"][:1];pid=dataset["cards"][0]["efhub_id"]
for mode in ("disabled","denied","allowed"):
 with tempfile.TemporaryDirectory(prefix="eg-capture-policy-") as tmp:
  d=pathlib.Path(tmp);log=d/"calls.jsonl";policy=d/"policy.py";cap=d/"capture.py"
  robots="User-agent: *\nContent-Signal: search=yes,ai-train=no,use=reference\nAllow: /\nCrawl-delay: 5\n"+(f"Disallow: /players/{pid}\n" if mode=="denied" else "")
  policy.write_text("import argparse,json,time\np=argparse.ArgumentParser();p.add_argument('--path');a=p.parse_args();assert a.path=='/robots.txt'\n"+f"with open({str(log)!r},'a') as f:f.write(json.dumps(['robots',time.monotonic()])+chr(10))\n"+f"print(json.dumps(dict(page={robots!r},snapshot=None)))\n")
  cap.write_text("import json,time,sys\n"+f"with open({str(log)!r},'a') as f:f.write(json.dumps(['capture',time.monotonic()])+chr(10))\n"+"print(json.dumps(dict(error='Synthetic capture stopped before media')));sys.exit(1)\n")
  env=dict(os.environ,EG_DATA=str(d/"data"),EG_PORT=PORT,EG_ENABLE_EFHUB_CAPTURE="1",EG_EFHUB_CAPTURE_HELPER=str(cap),EG_ENABLE_EFHUB_BROWSER_RESEARCH="0" if mode=="disabled" else "1",EG_EFHUB_BROWSER_RESEARCH_HELPER=str(policy))
  app=subprocess.Popen([BIN],env=env,stdout=subprocess.DEVNULL)
  def req(path,body=None,token=None):
   headers={"Content-Type":"application/json","X-EG-Token":token} if token else {}
   return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,json.dumps(body).encode() if body else None,headers),timeout=25))
  def fail(body,expected):
   try:req("/api/sports-capture/efhub",body,token);raise AssertionError("expected refusal")
   except urllib.error.HTTPError as e:
    error=json.load(e)["error"];assert e.code==400 and expected in error,(e.code,error)
  try:
   for _ in range(100):
    try:session=req("/api/session");break
    except OSError:time.sleep(.1)
   else:raise AssertionError("server startup failed")
   token=session["token"];initial=req("/api/state")
   assert session["efhub_capture"]==(mode!="disabled")
   body=dict(request_id=uuid.uuid4().hex,project_id=initial["project_id"],revision=initial["project"]["revision"],dataset=dataset,card_ids=[pid],rights_confirmed=True,allow_observed_display=False,build_mode="base")
   if mode=="disabled":
    fail(body,"Enable both");assert not log.exists()
   else:
    fail(dict(body,rights_confirmed=False),"Confirm rights");assert not log.exists()
    fail(body,"Public robots policy denies" if mode=="denied" else "Synthetic capture stopped")
    calls=[json.loads(x) for x in log.read_text().splitlines()]
    assert [x[0] for x in calls]==(["robots"] if mode=="denied" else ["robots","capture"]),calls
    if mode=="allowed":assert calls[1][1]-calls[0][1]>=4.99,calls
   assert req("/api/state")["project"]==initial["project"]
   print("PASS",mode,"capture permission/policy and no project mutation",flush=True)
  finally:app.terminate();app.wait(timeout=10)
