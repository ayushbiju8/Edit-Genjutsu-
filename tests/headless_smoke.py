"""Actual headless CLI and interactive-browser export parity + cancellation.

Requires a built editor, FFmpeg/ffprobe, installed Chromium and Playwright
for the interactive comparison only. The headless CLI itself has no
third-party Python dependencies.
"""
import io,json,os,pathlib,re,select,signal,subprocess,sys,tempfile,time,urllib.error,urllib.request,uuid
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=pathlib.Path(os.environ.get("EG_TEST_BINARY",sys.argv[1] if len(sys.argv)>1 else ROOT/"target/debug/edit-genjutsu")).resolve()
PORT=int(os.environ.get("EG_HEADLESS_TEST_PORT","17905"));BASE=f"http://127.0.0.1:{PORT}"
CLI=[sys.executable,str(ROOT/"scripts/headless-export.py")]

def frames(path):
    raw=subprocess.check_output(["ffmpeg","-v","error","-i",str(path),"-map","0:v:0","-f","framemd5","-"])
    return [x.rsplit(b",",1)[-1].strip() for x in raw.splitlines() if not x.startswith(b"#")]

with tempfile.TemporaryDirectory(prefix="eg-headless-test-") as tmp:
    tmp=pathlib.Path(tmp);data=tmp/"workspace";app=None;token="";active=""
    fixture=tmp/"graphic.png"
    image=Image.new("RGB",(640,360),"#473659");draw=ImageDraw.Draw(image)
    draw.rectangle((70,50,270,310),fill="#b5ec43");draw.ellipse((320,85,570,310),fill="#ff9555");image.save(fixture)
    tone=tmp/"calibration.wav"  # isolated technical signal, not music
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","sine=frequency=440:duration=5","-af","volume=0.1",str(tone)],check=True)

    def req(path,body=None,content_type="application/json"):
        headers={}
        if body is not None:
            headers={"Content-Type":content_type,"X-EG-Token":token,"X-EG-Project":active}
            if isinstance(body,dict):body=json.dumps(body).encode()
        with urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=30) as r:return json.load(r)
    def start():
        global app,token,active
        app=subprocess.Popen([str(BIN)],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
        for _ in range(100):
            try:token=req("/api/session")["token"];active=req("/api/state")["project_id"];return
            except OSError:time.sleep(.1)
        raise AssertionError("editor did not start")
    def stop():
        global app
        if app:app.terminate();app.wait(timeout=10);app=None
    def upload(path):
        boundary=uuid.uuid4().hex
        payload=(f"--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{path.name}\"\r\nContent-Type:application/octet-stream\r\n\r\n".encode()+path.read_bytes()+f"\r\n--{boundary}--\r\n".encode())
        return req("/api/upload",payload,f"multipart/form-data; boundary={boundary}")["asset"]
    def generate(brief):
        req("/api/generate",{"brief":brief,"provider":"local","duration":5})
        for _ in range(300):
            s=req("/api/state")
            if not s["running"]:
                assert s["project"]["clips"] and not any(e["phase"]=="failed" for e in s["events"]),s["events"]
                return
            time.sleep(.1)
        raise AssertionError("generation timed out")
    def launch_cli(extra):
        args=CLI+extra
        if os.environ.get("EG_CHROMIUM"):args+=["--chromium",os.environ["EG_CHROMIUM"]]
        if os.environ.get("EG_TEST_SINGLE_PROCESS"):args+=["--chromium-arg=--no-sandbox","--chromium-arg=--single-process"]
        return subprocess.Popen(args,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
    def cli(extra,expected=0):
        p=launch_cli(extra);out,_=p.communicate(timeout=240)
        assert p.returncode==expected,(p.returncode,out)
        return out
    try:
        start();first=active;upload(fixture);upload(tone);generate("Show the artwork. Focus on detail. End with the result.")
        second=req("/api/projects",{"label":"Other export candidate"})["id"];active=second
        generate("A different story. Show contrast. End with a detail.")
        stop()

        owned=["--data",str(data),"--binary",str(BIN)]
        listing=cli(owned+["--list-projects"]);assert first in listing and second in listing,listing
        output=tmp/"unattended.mp4"
        report=cli(owned+["--project",first,"--quality","720p","--output",str(output),"--timeout","200"])
        assert output.is_file() and "150 verified frames" in report,report
        assert len(frames(output))==150
        subprocess.run(["ffmpeg","-v","error","-i",str(output),"-f","null","-"],check=True)
        print("PASS unattended owned-server render, explicit non-active project, verified MP4")

        # Compare the GUI button path using the same saved project and engine.
        start();assert active==first
        mismatch=cli(["--connect-port",str(PORT),"--project",second,"--output",str(tmp/"mismatch.mp4")],expected=1)
        assert "different active project" in mismatch and req("/api/state")["project_id"]==first
        existing=tmp/"existing.mp4";existing.write_bytes(b"preserve")
        refused=cli(owned+["--output",str(existing)],expected=1)
        assert "already exists" in refused and existing.read_bytes()==b"preserve"
        with sync_playwright() as pw:
            opts={"headless":True,"args":["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]}
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):opts["args"].append("--single-process")
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_function("document.querySelectorAll('.clip').length>=12 && !document.querySelector('#export').disabled")
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=180000)
            href=page.locator("#resultLink").get_attribute("href");assert href and href.endswith(".mp4")
            interactive=data/href.lstrip("/")
            subprocess.run(["ffmpeg","-v","error","-i",str(interactive),"-f","null","-"],check=True)
            a,b=frames(output),frames(interactive);assert len(a)==len(b)==150
            assert a==b,f"Different decoded frames: {sum(x!=y for x,y in zip(a,b))}"
            assert not errors,errors
            browser.close()
        print("PASS headless and interactive: all 150 decoded video-frame MD5s identical")

        # A competing interactive export must not be cancelled by an
        # unsuccessful connected CLI job. Prove the original still accepts
        # its first JPEG, then cancel that original ourselves.
        manual=req("/api/export",{"revision":req("/api/state")["project"]["revision"],"quality":"720p"})
        blocked=cli(["--connect-port",str(PORT),"--output",str(tmp/"blocked.mp4")],expected=1)
        assert "Another export is running" in blocked,blocked
        assert not (tmp/"blocked.mp4").exists()
        jpg=io.BytesIO();Image.new("RGB",(720,1280),"purple").save(jpg,"JPEG")
        assert req(f"/api/export/{manual['id']}/frame/0",jpg.getvalue(),"image/jpeg")["next"]==1
        req(f"/api/export/{manual['id']}/abort",{})
        assert not list((data/"frames").glob("*/"))

        # Three interrupt timings: creation/response boundary, mid capture,
        # and later capture via SIGTERM. Abort only each CLI's exact own ID.
        for name,progress,sig in [("early",None,signal.SIGINT),("mid",15,signal.SIGINT),("late",60,signal.SIGTERM)]:
            cancelled_dest=tmp/f"cancelled-{name}.mp4"
            p=launch_cli(["--connect-port",str(PORT),"--quality","720p","--output",str(cancelled_dest),"--timeout","200"])
            lines=[]
            try:
                if progress is None:
                    for _ in range(3000):
                        if list((data/"frames").glob("*/")):break
                        if p.poll() is not None:raise AssertionError(p.communicate()[0])
                        time.sleep(.01)
                    else:raise AssertionError("CLI never started its own export")
                else:
                    until=time.monotonic()+90
                    while time.monotonic()<until:
                        if select.select([p.stdout],[],[],.2)[0]:
                            line=p.stdout.readline();lines.append(line)
                            match=re.match(r"Export (\d+)%",line)
                            if match and int(match.group(1))>=progress:break
                        if p.poll() is not None:raise AssertionError("".join(lines)+p.communicate()[0])
                    else:raise AssertionError(f"CLI never reached {progress}%")
                p.send_signal(sig);rest,_=p.communicate(timeout=30);cancel_log="".join(lines)+rest
                assert p.returncode==130,cancel_log
                for _ in range(100):
                    if not list((data/"frames").glob("*/")):break
                    time.sleep(.05)
                assert not cancelled_dest.exists() and not list((data/"frames").glob("*/")),(cancel_log,cancelled_dest.exists(),list((data/"frames").glob("*/")))
                assert app.poll() is None and req("/api/state")["project_id"]==first
                print(f"PASS {name} interrupt (signal {sig.name}): no output, no orphan scratch, connected service preserved")
            finally:
                if p.poll() is None:p.kill();p.communicate()
        print("PASS explicit connect mismatch, existing output protection, competing export preserved")
    finally:
        stop()
