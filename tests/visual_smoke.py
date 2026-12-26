"""Actual local source inspection, autonomous fit, cache and privacy guard."""
import hashlib,json,os,pathlib,subprocess,tempfile,time,threading,urllib.error,urllib.request
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=pathlib.Path(__file__).resolve().parents[1];BASE="http://127.0.0.1:17895"
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
prompts=[]
PLAN={"title":"External fixture","scenes":[{"headline":"A","detail":"First","creative":{"visual":"asset_1","effects":{"fit":"cover"}}},{"headline":"B","detail":"Second"},{"headline":"C","detail":"Third"}]}
class Gateway(BaseHTTPRequestHandler):
    def do_POST(self):
        payload=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        prompts.append(payload["messages"][0]["content"])
        raw=json.dumps({"choices":[{"message":{"content":json.dumps(PLAN)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
    def log_message(self,*args):pass

with tempfile.TemporaryDirectory(prefix="eg-visual-qa-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";wide=root/"private-wide.png";video=root/"private-changing.webm"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=red:s=400x100","-frames:v","1","-threads","1",str(wide)],check=True)
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=black:s=320x180:r=30:d=1","-f","lavfi","-i","color=c=white:s=320x180:r=30:d=1","-filter_complex","[0:v][1:v]concat=n=2:v=1:a=0[v]","-map","[v]","-c:v","libvpx","-deadline","realtime","-cpu-used","6","-threads","1",str(video)],check=True)
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Gateway);threading.Thread(target=gateway.serve_forever,daemon=True).start()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT="17895",EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="mock-only",EG_LLM_MODEL="mock-free"),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None,ctype="application/json",auth=True):
        headers={}
        if body is not None:
            headers={"Content-Type":ctype}
            if auth:headers["X-EG-Token"]=token
            if isinstance(body,dict):body=json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=45))
    def upload(path):
        body=b'--visualqa\r\nContent-Disposition: form-data; name="file"; filename="'+path.name.encode()+b'"\r\nContent-Type: application/octet-stream\r\n\r\n'+path.read_bytes()+b'\r\n--visualqa--\r\n'
        return req("/api/upload",body,"multipart/form-data; boundary=visualqa")["asset"]
    def inspect(id):return req("/api/visual/"+id+"/inspect",{})
    def generate(brief,provider="local"):
        before=req("/api/state");seq=before["events"][-1]["seq"] if before["events"] else 0
        req("/api/generate",{"brief":brief,"duration":5,"provider":provider})
        for _ in range(300):
            s=req("/api/state")
            if not s["running"]:break
            time.sleep(.1)
        else:raise AssertionError("Visual generation timed out")
        events=[e for e in s["events"] if e["seq"]>seq]
        assert not [e for e in events if e["phase"]=="failed"],events
        return s["project"],events
    def reject(path,auth=True,allowed=(400,404)):
        try:req(path,{},auth=auth);raise AssertionError("expected refused inspection")
        except urllib.error.HTTPError as e:assert e.code in allowed,(e.code,e.read())
    try:
        for _ in range(100):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        assert token
        original_project=req("/api/state")["project_id"]
        a=upload(wide);source=data/a["url"].lstrip("/");digest=hashlib.sha256(source.read_bytes()).hexdigest()
        # A local plan autonomously uses the measured aspect without full analysis.
        p,events=generate("Original artwork. Show the result. Finish the story.")
        media=[c for c in p["clips"] if c["track"]=="Media"]
        assert media and all(c["effects"]["fit"]=="contain" for c in media)
        assert any(e["worker"]=="Assets" and "bounded local source metadata" in e["message"] and e["phase"]=="committed" for e in events)
        assert sum("Measuring selected source aspect locally" in e["message"] for e in events)==1
        reject("/api/visual/"+a["id"]+"/inspect",auth=False,allowed=(403,))
        before=req("/api/state")["project"]
        first=inspect(a["id"]);r=first["report"]
        assert first["cached"] is False and r["decoded_samples"]==r["requested_samples"]==1
        assert (r["width"],r["height"],r["display_aspect"])==(400,100,4.0)
        assert r["summary"]["mean_rgb"][0]>245 and r["summary"]["mean_rgb"][1]<15 and r["summary"]["mean_rgb"][2]<15,r
        assert r["summary"]["mean_saturation_pct"]>95 and 18<r["summary"]["mean_luma_pct"]<25
        assert r["fit"]["mode"]=="contain" and r["fit"]["cover_crop_pct"]>65
        assert req("/api/state")["project"]==before
        second=inspect(a["id"]);assert second["cached"] is True and second["report"]==r
        p,events=generate("Original artwork. Show the result. Finish the story.")
        assert all(c["effects"]["fit"]=="contain" for c in p["clips"] if c["track"]=="Media")
        assert any("local source inspection" in e["message"] and e["phase"]=="committed" for e in events)
        assert not any("Measuring selected source aspect locally" in e["message"] for e in events)
        p,events=generate("Use cover fit. Display the artwork. End the story.")
        assert all(c["effects"]["fit"]=="cover" for c in p["clips"] if c["track"]=="Media")
        assert any("explicit local cover fit" in e["message"] for e in events)
        assert not any("Measuring selected source aspect locally" in e["message"] for e in events)
        p,events=generate("Use contain fit. Display the artwork. End the story.")
        assert all(c["effects"]["fit"]=="contain" for c in p["clips"] if c["track"]=="Media")
        # Optional model sees only existing alias metadata, never inspection report.
        p,events=generate("Keep the model asset choice.","freellm")
        assert [c for c in p["clips"] if c["track"]=="Media"][0]["effects"]["fit"]=="cover"
        assert prompts and not any(label in prompts[-1] for label in ["private-wide",a["id"],a["url"],"mean_luma_pct","display_aspect","cover_crop_pct","local source inspection"])
        b=upload(video);vr=inspect(b["id"])["report"]
        assert (vr["width"],vr["height"])==(320,180) and vr["requested_samples"]==4 and vr["decoded_samples"]==4,vr
        assert len(vr["samples"])==4 and vr["samples"][0]["metrics"]["dark_pixels_pct"]>98
        assert vr["samples"][-1]["metrics"]["bright_pixels_pct"]>98
        assert vr["summary"]["sampled_change_pairs"]==3 and vr["summary"]["mean_sample_rgb_change_pct"]>20,vr
        assert hashlib.sha256(source.read_bytes()).hexdigest()==digest
        reject("/api/visual/not-a-source/inspect")
        req("/api/projects",{"label":"Isolated project"});reject("/api/visual/"+a["id"]+"/inspect")
        req("/api/projects/open",{"id":original_project});assert inspect(a["id"])["cached"] is True
        # Changed source fingerprint invalidates the derived cache rather than presenting stale values.
        subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=blue:s=400x100","-frames:v","1","-threads","1","-y",str(source)],check=True)
        changed=inspect(a["id"]);assert changed["cached"] is False and changed["report"]["summary"]["mean_rgb"][2]>245,changed
        print(f"PASS: local metadata auto-fit, real sampled red image/black-white video, cache and file change, provider prompt privacy, explicit fit, active-project isolation; RGB change {vr['summary']['mean_sample_rgb_change_pct']}%")
    finally:
        app.terminate();app.wait(timeout=10);gateway.shutdown();gateway.server_close()
