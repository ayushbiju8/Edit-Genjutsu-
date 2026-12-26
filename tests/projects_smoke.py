"""Disposable real-service workspace lifecycle and restart test."""
import json, os, pathlib, subprocess, tempfile, time, urllib.error, urllib.request
ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17887"))
BASE=f"http://127.0.0.1:{PORT}"

with tempfile.TemporaryDirectory(prefix="eg-projects-") as temp:
    root=pathlib.Path(temp)
    legacy={"revision":7,"title":"Legacy","duration":5.0,"fps":30,"width":1080,"height":1920,"brief":"Legacy script","assets":[],"clips":[]}
    legacy_bytes=json.dumps(legacy).encode()
    (root/"project.json").write_bytes(legacy_bytes)
    # Generate a verified PNG with FFmpeg instead of relying on a codec fixture.
    image=root/"fixture.png"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=purple:s=64x64","-frames:v","1","-threads","1","-y",str(image)],check=True)
    PNG=image.read_bytes()
    env=dict(os.environ,EG_DATA=temp,EG_PORT=str(PORT))
    binary=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
    app=None
    token=""
    def req(path,data=None,context=None,content_type="application/json",raw=False,auth=True):
        headers={}
        if data is not None:
            if auth:headers["X-EG-Token"]=token
            if context:headers["X-EG-Project"]=context
            headers["Content-Type"]=content_type
            if isinstance(data,dict):data=json.dumps(data).encode()
        r=urllib.request.Request(BASE+path,data,headers)
        with urllib.request.urlopen(r,timeout=30) as v:
            return v.read() if raw else json.load(v)
    def reject(path,data,code,context=None,auth=True):
        try:req(path,data,context=context,auth=auth);raise AssertionError("expected rejection: "+path)
        except urllib.error.HTTPError as e:assert e.code==code,(path,e.code,e.read())
    def start():
        global app,token
        app=subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL)
        for _ in range(100):
            try:token=req("/api/session")["token"];return
            except OSError:time.sleep(.05)
        raise AssertionError("service failed to start")
    def stop():
        global app
        if app is not None: app.terminate();app.wait(timeout=10);app=None
    def state():return req("/api/state")
    def upload(name,context):
        boundary="EGProjectFixtureBoundary"
        body=(f"--{boundary}\r\nContent-Disposition: form-data; name=\"media\"; filename=\"{name}\"\r\nContent-Type: image/png\r\n\r\n").encode()+PNG+f"\r\n--{boundary}--\r\n".encode()
        return req("/api/upload",body,context,f"multipart/form-data; boundary={boundary}")["asset"]
    def clip(id,asset,text):
        return {"id":id,"track":"Media","start":0,"duration":2,"asset_id":asset["id"],"text":text,"style":"media","motion":"none"}
    def edit(command,context,revision=None):
        if revision is None:revision=state()["revision"]
        return req("/api/edit",{"revision":revision,"command":command},context)
    try:
        start()
        a=state()["project_id"];assert state()["project"]==legacy
        image_a=upload("a.png",a)
        assert req(image_a["url"],raw=True)==PNG
        c=clip("A",image_a,"original")
        edit({"op":"add","clip":c},a)
        c["text"]="edited"
        edit({"op":"update","clip":c},a)
        req("/api/history/undo",{},a)
        assert state()["project"]["clips"][0]["text"]=="original"
        rev=state()["revision"]
        stop();start()
        assert state()["project_id"]==a and state()["revision"]==rev
        req("/api/history/redo",{},a)
        assert state()["project"]["clips"][0]["text"]=="edited"
        stale_revision=state()["revision"]
        stale_seq=state()["events"][-1]["seq"]
        reject("/api/projects",{"label":"unauthorized"},403,auth=False)
        b=req("/api/projects",{"label":"Second project"},a)["id"]
        assert b!=a
        assert state()["project"]["assets"]==[] and state()["project"]["clips"]==[]
        switched=req(f"/api/state?since={stale_seq}&revision={stale_revision}&project_id={a}")
        assert switched["reset"] and switched["project_id"]==b and switched["project"]
        reject("/api/edit",{"revision":stale_revision,"command":{"op":"add","clip":c}},409)
        reject("/api/history/undo",{},409,a)
        reject("/api/edit",{"revision":state()["revision"],"command":{"op":"add","clip":c}},400,b)
        reject(image_a["url"],None,404)
        image_b=upload("b.png",b)
        edit({"op":"add","clip":clip("B",image_b,"second")},b)
        # Switching/creating while generating or exporting must fail.
        req("/api/generate",{"brief":"Create a separate reel. Make it clear. Finish the story.","provider":"local","duration":5},b)
        reject("/api/projects/open",{"id":a},409,b)
        reject("/api/projects",{"label":"blocked"},409,b)
        req("/api/cancel",{},b)
        for _ in range(200):
            if not state()["running"]:break
            time.sleep(.05)
        assert not state()["running"]
        x=req("/api/export",{"quality":"720p","revision":state()["revision"]},b)
        reject("/api/projects/open",{"id":a},409,b)
        reject("/api/projects",{"label":"blocked"},409,b)
        req(f"/api/export/{x['id']}/abort",{},b)
        req("/api/projects/open",{"id":a},b)
        assert req(image_a["url"],raw=True)==PNG
        reject(image_b["url"],None,404)
        assert state()["project"]["clips"][0]["id"]=="A"
        assert state()["project"]["clips"][0]["text"]=="edited"
        req("/api/history/undo",{},a)
        assert state()["project"]["clips"][0]["text"]=="original"
        stop();start()
        assert state()["project_id"]==a
        req("/api/history/redo",{},a)
        assert state()["project"]["clips"][0]["text"]=="edited"
        req("/api/projects/open",{"id":b},a)
        assert state()["project_id"]==b
        assert req(image_b["url"],raw=True)==PNG
        reject("/api/projects/open",{"id":"../active"},400,b)
        listing=req("/api/projects")
        assert listing["active"]==b and {p["id"] for p in listing["projects"]}=={a,b}
        stop();start()
        assert state()["project_id"]==b
        assert (root/"project.json").read_bytes()==legacy_bytes
        assert len(list((root/"projects").glob("*.json")))==2
        assert not list((root/"projects").glob("*.tmp"))
        print("PASS: legacy migration, independent clips/assets and media gate, active-project revision reset, busy-job switch rejection, durable undo/redo across restart, workspace selection retained")
    finally:stop()
