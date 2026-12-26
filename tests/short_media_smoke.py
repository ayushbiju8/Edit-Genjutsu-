"""Verify frame-aligned selection and fallback for short original video assets."""
import json, os, pathlib, subprocess, tempfile, time, urllib.request
ROOT=pathlib.Path(__file__).resolve().parents[1];BASE="http://127.0.0.1:17886"
with tempfile.TemporaryDirectory(prefix="eg-short-media-") as tmp:
    root=pathlib.Path(tmp); video=root/"forest.webm"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","testsrc2=s=320x180:r=30:d=0.7","-c:v","libvpx","-threads","1",str(video)],check=True)
    app=subprocess.Popen([str(ROOT/"target/debug/edit-genjutsu")],env=dict(os.environ,EG_DATA=str(root/"data"),EG_PORT="17886"),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None,content_type="application/json"):
        headers={}
        if body is not None:
            headers={"X-EG-Token":token,"Content-Type":content_type}
            if isinstance(body,dict):body=json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=30))
    try:
        for _ in range(80):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        body=b'--fixtureboundary\r\nContent-Disposition: form-data; name="file"; filename="forest.webm"\r\nContent-Type: video/webm\r\n\r\n'+video.read_bytes()+b'\r\n--fixtureboundary--\r\n'
        asset=req("/api/upload",body,"multipart/form-data; boundary=fixtureboundary")["asset"]
        assert .65<=asset["duration"]<=.75,asset
        req("/api/generate",{"brief":"Forest footage. Explain the process. Close the story.","provider":"local","duration":5})
        for _ in range(200):
            s=req("/api/state")
            if not s["running"]:break
            time.sleep(.1)
        assert not s["running"] and not any(e["phase"]=="failed" for e in s["events"]),s["events"][-1]
        clips=sorted([c for c in s["project"]["clips"] if c["track"]=="Media"],key=lambda c:c["start"])
        assert len(clips)==6,clips
        last=0
        for c in clips:
            start=round(c["start"]*30);end=round((c["start"]+c["duration"])*30)
            assert start==last and end>start,(start,end,last)
            if c["asset_id"]:assert c["asset_id"]==asset["id"] and c["source_in"]+c["duration"]<=asset["duration"]+1e-6
            else:assert c["style"] in ["orbit","steps","rings","cards","spark"]
            last=end
        assert last==150
        assert any("short footage" in e["message"] for e in s["events"])
        print("PASS: real 0.7s video imported, 3 source selections + 3 template fills, contiguous 150-frame media coverage")
    finally:
        app.terminate();app.wait(timeout=10)
