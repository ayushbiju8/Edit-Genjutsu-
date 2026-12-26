"""Cancellation during final verification, using a real encoder and delayed probe."""
import json, os, pathlib, shutil, subprocess, sys, tempfile, threading, time, urllib.error, urllib.request
ROOT=pathlib.Path(__file__).resolve().parents[1]
BASE="http://127.0.0.1:17884"
with tempfile.TemporaryDirectory(prefix="eg-cancel-") as tmp:
    root=pathlib.Path(tmp); wrapper=root/"ffprobe"; entered=root/"probe-entered"
    actual=shutil.which("ffprobe");assert actual
    # Sleep before the real probe to make the cancellation window deterministic.
    # No fake media or success metadata is returned.
    wrapper.write_text(f"#!{sys.executable}\nimport os,sys,time,pathlib\npathlib.Path({str(entered)!r}).touch()\ntime.sleep(15)\nos.execv({actual!r}, [{actual!r}]+sys.argv[1:])\n")
    wrapper.chmod(0o755)
    data=root/"data"
    app=subprocess.Popen([str(ROOT/"target/debug/edit-genjutsu")],env=dict(os.environ,PATH=f"{root}:{os.environ['PATH']}",EG_DATA=str(data),EG_PORT="17884"),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None):
        headers={}
        if body is not None:
            headers={"X-EG-Token":token,"Content-Type":"image/jpeg" if isinstance(body,bytes) else "application/json"}
            if not isinstance(body,bytes):body=json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=30))
    try:
        for _ in range(80):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        assert token
        req("/api/generate",{"brief":"Verify the frame. Cancel the job. Start again.","provider":"local","duration":5})
        for _ in range(200):
            state=req("/api/state")
            if not state["running"]:break
            time.sleep(.1)
        p=state["project"]
        exp=req("/api/export",{"revision":p["revision"],"quality":"720p"})
        source=root/"frame.jpg"
        subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=purple:s=720x1280","-frames:v","1","-threads","1",str(source)],check=True)
        frame=source.read_bytes(); key=exp["id"]
        for n in range(exp["frames"]):req(f"/api/export/{key}/frame/{n}",frame)
        statuses=[]
        def finalize():
            try:req(f"/api/export/{key}/finish",{});statuses.append(200)
            except urllib.error.HTTPError as e:statuses.append(e.code)
        worker=threading.Thread(target=finalize);worker.start()
        for _ in range(200):
            if entered.exists():break
            time.sleep(.05)
        assert entered.exists(),"encoder did not reach real verification"
        start=time.monotonic();req(f"/api/export/{key}/abort",{});elapsed=time.monotonic()-start
        worker.join(timeout=10);assert statuses==[409],statuses
        assert elapsed<5,elapsed
        assert not list((data/"exports").iterdir()) and not list((data/"frames").iterdir())
        # A new export is accepted immediately after cancellation.
        next_job=req("/api/export",{"revision":p["revision"],"quality":"720p"})
        req(f"/api/export/{next_job['id']}/abort",{})
        print(f"PASS: final verification cancelled in {elapsed:.3f}s, no partial result, next export accepted")
    finally:
        app.terminate();app.wait(timeout=10)
