"""Actual service revision transactions, local rule and loopback mock AI."""
import json,os,pathlib,subprocess,tempfile,threading,time,urllib.error,urllib.request
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=pathlib.Path(__file__).resolve().parents[1]
BASE="http://127.0.0.1:17889"
responses=[]
prompts=[]
delay=threading.Event()
class Gateway(BaseHTTPRequestHandler):
    def do_POST(self):
        payload=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        prompts.append(payload["messages"][0]["content"])
        response=responses.pop(0)
        if response=="delay":
            delay.wait(10)
            response={"edits":[{"op":"set_layout","clip":"clip_1","layout":"hero"}]}
        raw=json.dumps({"choices":[{"message":{"content":json.dumps(response)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
    def log_message(self,*args):pass

with tempfile.TemporaryDirectory(prefix="eg-revision-") as temp:
    root=pathlib.Path(temp)
    image=root/"PRIVATE_FILE.png"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=purple:s=64x64","-frames:v","1","-threads","1","-y",str(image)],check=True)
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Gateway)
    threading.Thread(target=gateway.serve_forever,daemon=True).start()
    env=dict(os.environ,EG_DATA=str(root/"data"),EG_PORT="17889",EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="mock-key",EG_LLM_MODEL="mock-free")
    binary=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
    app=subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL)
    token=""
    def req(path,data=None,ctype="application/json"):
        h={}
        if data is not None:
            h={"X-EG-Token":token,"Content-Type":ctype}
            if isinstance(data,dict):data=json.dumps(data).encode()
        with urllib.request.urlopen(urllib.request.Request(BASE+path,data,h),timeout=30) as r:return json.load(r)
    def state():return req("/api/state")
    def reject(path,data,status):
        try:req(path,data);raise AssertionError("expected rejection")
        except urllib.error.HTTPError as e:assert e.code==status,(e.code,e.read())
    def add(c):req("/api/edit",{"revision":state()["revision"],"command":{"op":"add","clip":c}})
    def revise(brief,provider="local",scope=None,revision=None,project_id=None):
        s=state()
        return req("/api/revise",{"project_id":project_id or s["project_id"],"revision":s["revision"] if revision is None else revision,"brief":brief,"provider":provider,"clip_id":scope})
    def wait_job():
        for _ in range(200):
            s=state()
            if not s["running"]:return s
            time.sleep(.05)
        raise AssertionError("revision job did not finish")
    def latest_changes(s,seq):return [e for e in s["events"] if e["seq"]>seq and e["phase"]=="committed"]
    def equivalent(a,b):
        return {k:v for k,v in a.items() if k!="revision"}=={k:v for k,v in b.items() if k!="revision"}
    try:
        for _ in range(100):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.05)
        assert token
        boundary="RevisionFixture"
        bytes_=f"--{boundary}\r\nContent-Disposition: form-data; name=\"media\"; filename=\"PRIVATE_FILE.png\"\r\nContent-Type: image/png\r\n\r\n".encode()+image.read_bytes()+f"\r\n--{boundary}--\r\n".encode()
        asset=req("/api/upload",bytes_,f"multipart/form-data; boundary={boundary}")["asset"]
        add({"id":"PRIVATE_SCENE_ID","track":"Scenes","start":0,"duration":5,"text":"PRIVATE_HEADLINE"})
        add({"id":"PRIVATE_VOICE_ID","track":"Voice","start":0,"duration":5,"text":"PRIVATE_NARRATION"})
        add({"id":"PRIVATE_MEDIA_ID","track":"Media","start":0,"duration":5,"text":"PRIVATE_MEDIA_TEXT","style":"orbit"})
        original=state();p=original["project"];seq=original["events"][-1]["seq"]
        revise("Poster layout, quieter audio and contain media")
        s=wait_job();assert s["revision"]==original["revision"]+1
        assert s["project"]["clips"][0]["layout"]=="poster"
        assert s["project"]["clips"][1]["volume"]==.75
        assert s["project"]["clips"][2]["effects"]["fit"]=="contain"
        assert {e["worker"] for e in latest_changes(s,seq)}=={"Director","Sound","Colour"}
        assert all(e["target"] in {"PRIVATE_SCENE_ID","PRIVATE_VOICE_ID","PRIVATE_MEDIA_ID"} for e in latest_changes(s,seq))
        req("/api/history/undo",{});assert equivalent(state()["project"],p)
        req("/api/history/redo",{});local=state()["project"]
        # Local keyword parsing must not reinterpret negation or competing choices
        # as a positive edit. Exact selected scene is already poster.
        for brief in ["Do not switch the layout to hero","Don't switch to hero","Poster and hero","Dark paper","Keep poster but use hero","Anything other than hero","Refrain from hero"]:
            before=state();seq=before["events"][-1]["seq"]
            revise(brief,scope="PRIVATE_SCENE_ID")
            negative=wait_job()
            assert negative["project"]==before["project"],(brief,negative["project"])
            assert negative["revision"]==before["revision"]
            assert not latest_changes(negative,seq) and negative["events"][-1]["phase"]=="failed",(brief,negative["events"][-1])
        # No hidden undo entry from rejected local plans.
        req("/api/history/undo",{});assert equivalent(state()["project"],p)
        req("/api/history/redo",{});local=state()["project"]
        previous=state();seq=previous["events"][-1]["seq"]
        responses.append({"edits":[
            {"op":"set_text","clip":"clip_1","text":"New explicit headline"},
            {"op":"set_media","clip":"clip_3","asset":"asset_1"},
            {"op":"set_transform","clip":"clip_3","transform":{"scale":1.2}},
            {"op":"set_transform","clip":"clip_3","transform":{"opacity":.8}},
            {"op":"set_effects","clip":"clip_3","effects":{"saturation":.6}},
            {"op":"trim","clip":"clip_3","start_frame":0,"end_frame":120}]})
        revise("Set headline to New explicit headline and refine media","freellm")
        s=wait_job();assert s["revision"]==previous["revision"]+1
        c=s["project"]["clips"]
        assert c[0]["text"]=="New explicit headline" and c[2]["asset_id"]==asset["id"]
        assert c[2]["scale"]==1.2 and c[2]["opacity"]==.8 and c[2]["effects"]["saturation"]==.6
        assert c[2]["effects"]["fit"]=="contain" and c[2]["duration"]==4
        assert {e["worker"] for e in latest_changes(s,seq)}=={"Script","Assets","Motion","Colour","Cut"}
        assert "PRIVATE_" not in prompts[0] and asset["id"] not in prompts[0] and asset["url"] not in prompts[0]
        assert "asset_1" in prompts[0] and "clip_3" in prompts[0]
        valid=s["project"]
        # Mock-model competing assignments (including a net-zero hero→poster
        # sequence) and pure no-ops must not emit phantom committed events.
        for plan in [
            [{"op":"set_layout","clip":"clip_1","layout":"hero"},{"op":"set_layout","clip":"clip_1","layout":"poster"}],
            [{"op":"set_layout","clip":"clip_1","layout":"hero"},{"op":"set_layout","clip":"clip_1","layout":"hero"}],
            [{"op":"set_transform","clip":"clip_1","transform":{"x":25}},{"op":"set_transform","clip":"clip_1","transform":{"x":0}}],
            [{"op":"set_layout","clip":"clip_1","layout":"poster"}],
        ]:
            before=state();seq=before["events"][-1]["seq"]
            responses.append({"edits":plan})
            revise("Test conflicting or no-op plan","freellm",scope="PRIVATE_SCENE_ID")
            rejected=wait_job()
            assert rejected["project"]==valid and rejected["revision"]==before["revision"],(plan,rejected["project"])
            assert not latest_changes(rejected,seq) and rejected["events"][-1]["phase"]=="failed",(plan,rejected["events"][-1])
        # Invalid second action must roll back even the valid first action.
        responses.append({"edits":[{"op":"set_layout","clip":"clip_1","layout":"hero"},{"op":"set_volume","clip":"clip_99","volume":.4}]})
        seq=s["events"][-1]["seq"];revise("Try an invalid plan","freellm")
        invalid=wait_job();assert invalid["project"]==valid
        assert not latest_changes(invalid,seq) and invalid["events"][-1]["phase"]=="failed"
        reject("/api/revise",{"project_id":s["project_id"],"revision":s["revision"]-1,"brief":"hero","provider":"local"},409)
        reject("/api/revise",{"project_id":"other","revision":s["revision"],"brief":"hero","provider":"local"},409)
        # Scope aliases are renumbered locally, and outside alias is rejected.
        responses.append({"edits":[{"op":"set_motion","clip":"clip_2","motion":"pop"}]})
        revise("Pop","freellm",scope="PRIVATE_MEDIA_ID");assert wait_job()["project"]==valid
        # Cancelling while the mock provider is outstanding cannot commit.
        responses.append("delay")
        revise("Hero layout","freellm")
        reject("/api/projects",{"label":"busy"},409)
        req("/api/cancel",{});delay.set();assert wait_job()["project"]==valid
        # Invalid/stale/cancelled attempts did not add undo steps.
        req("/api/history/undo",{});assert equivalent(state()["project"],local)
        # Real deterministic selected-clip change leaves other clips untouched.
        revise("drift",scope="PRIVATE_MEDIA_ID");q=wait_job()["project"]
        assert q["clips"][2]["motion"]=="drift" and q["clips"][:2]==local["clips"][:2]
        print("PASS: local and mock-model revisions; alias-only prompt; atomic rollback, negation/conflict/no-op rejection, scoped/revision guards, cancellation, real worker events, one-step undo/redo")
    finally:
        delay.set();app.terminate();app.wait(timeout=10);gateway.shutdown();gateway.server_close()
