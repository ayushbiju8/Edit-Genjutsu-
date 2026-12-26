"""Compare fixed-input export pipeline timings and scratch use on Linux.

Run with one or more built Edit Genjutsu binaries as arguments. The browser
is deliberately excluded; all binaries receive identical JPEG bytes.
"""
import argparse, io, json, os, pathlib, statistics, subprocess, tempfile, threading, time, urllib.request
from PIL import Image, ImageDraw

def fixture():
    frames = []
    for n in range(150):
        im = Image.new("RGB", (1080, 1920), "#e3bc73")
        d = ImageDraw.Draw(im)
        for x in range(-1920, 1081, 19):
            d.line((x, 0, x+1920, 1920), fill="#ce9c59", width=2)
        x = 150+round(n*3.2)
        d.rounded_rectangle((x,610,x+420,1160), 30, fill="#583271")
        d.ellipse((x+80,745,x+340,1005),fill="#bbef58")
        out = io.BytesIO()
        im.save(out,"JPEG",quality=93)
        frames.append(out.getvalue())
    return frames

def trial(binary, frames, port):
    with tempfile.TemporaryDirectory(prefix="eg-benchmark-") as tmp:
        root=pathlib.Path(tmp)
        app=subprocess.Popen([str(binary)],env=dict(os.environ,EG_DATA=tmp,EG_PORT=str(port)),stdout=subprocess.DEVNULL)
        base=f"http://127.0.0.1:{port}"; token=""
        stop=threading.Event(); stats={"scratch_bytes":0,"jpeg_bytes":0}
        def req(path,body=None):
            headers={}
            if body is not None:
                headers={"X-EG-Token":token,"Content-Type":"image/jpeg" if isinstance(body,bytes) else "application/json"}
                if not isinstance(body,bytes):body=json.dumps(body).encode()
            return json.load(urllib.request.urlopen(urllib.request.Request(base+path,body,headers),timeout=90))
        def sample():
            while not stop.is_set():
                size=jpg=0
                for p in (root/"frames").rglob("*"):
                    try:
                        if p.is_file():
                            n=p.stat().st_size;size+=n
                            if p.suffix==".jpg":jpg+=n
                    except OSError:pass
                stats["scratch_bytes"]=max(stats["scratch_bytes"],size)
                stats["jpeg_bytes"]=max(stats["jpeg_bytes"],jpg)
                stop.wait(.025)
        monitor=threading.Thread(target=sample,daemon=True)
        try:
            for _ in range(100):
                try:token=req("/api/session")["token"];break
                except OSError:time.sleep(.1)
            assert token
            req("/api/generate",{"brief":"Fixed benchmark. Move the shape. Review the result.","provider":"local","duration":5})
            for _ in range(200):
                state=req("/api/state")
                if not state["running"]:break
                time.sleep(.1)
            assert not state["running"]
            monitor.start(); started=time.monotonic()
            exp=req("/api/export",{"revision":state["project"]["revision"],"quality":"1080p"})
            assert exp["frames"]==len(frames)
            for n,frame in enumerate(frames):req(f"/api/export/{exp['id']}/frame/{n}",frame)
            uploaded=time.monotonic()
            result=req(f"/api/export/{exp['id']}/finish",{})
            elapsed=time.monotonic()-started
            stop.set();monitor.join()
            video=root/result["url"].lstrip("/")
            assert result["frames"]==150
            subprocess.run(["ffmpeg","-v","error","-i",str(video),"-f","null","-"],check=True)
            return dict(stats,total_seconds=round(elapsed,3),upload_seconds=round(uploaded-started,3),file_bytes=video.stat().st_size)
        finally:
            stop.set()
            if monitor.is_alive():monitor.join()
            app.terminate();app.wait(timeout=10)

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries",nargs="+",type=pathlib.Path)
    parser.add_argument("--trials",type=int,default=2)
    args=parser.parse_args(); frames=fixture()
    print(json.dumps({"fixture_frames":len(frames),"fixture_bytes":sum(map(len,frames))}),flush=True)
    for idx,b in enumerate(args.binaries):
        rows=[trial(b.resolve(),frames,17890+idx) for _ in range(args.trials)]
        print(json.dumps({"binary":str(b),"trials":rows,"median":{k:statistics.median(r[k] for r in rows) for k in rows[0]}}),flush=True)
