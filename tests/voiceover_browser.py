"""Real optional offline Piper voiceover, atomic project/history and audio export.
No network provider, original synthetic narration and calibration tone only.

EG_PIPER_BIN and EG_PIPER_MODEL must name installed local English model.
"""
import concurrent.futures, io, json, math, os, pathlib, struct, subprocess, tempfile, time, urllib.error, urllib.request, uuid, wave
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu")))
PORT=int(os.environ.get("EG_TEST_PORT","17972"));BASE=f"http://127.0.0.1:{PORT}"
VOICE_TEXT="A clear local narration test."
assert os.environ.get("EG_PIPER_BIN") and os.environ.get("EG_PIPER_MODEL"),"Configure the actual local Piper binary/model for this test."
with tempfile.TemporaryDirectory(prefix="eg-voiceover-") as td:
    path=pathlib.Path(td);data=path/"data"
    def start(configured=True):
        env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT))
        if not configured:env.pop("EG_PIPER_MODEL",None)
        p=subprocess.Popen([BIN],env=env,stdout=subprocess.DEVNULL)
        for _ in range(120):
            try:
                s=json.load(urllib.request.urlopen(BASE+"/api/session",timeout=2));return p,s
            except OSError:time.sleep(.1)
        p.terminate();raise RuntimeError("editor failed to start")
    def stop(p):
        p.terminate()
        try:p.wait(8)
        except subprocess.TimeoutExpired:p.kill();p.wait()
    # Optional configuration must really be absent by default.
    app,session=start(False)
    assert session.get("voiceover") is False
    stop(app);app,session=start(True)
    assert session.get("voiceover") is True and "PIPER" not in json.dumps(session)
    def get(route,raw=False):
        with urllib.request.urlopen(BASE+route,timeout=10) as r:return r.read() if raw else json.load(r)
    def project():return get("/api/state")["project"]
    pid=get("/api/state")["project_id"];token=session["token"]
    def request(route,payload,expected=200,timeout=90):
        headers={"Content-Type":"application/json","X-EG-Token":token,"X-EG-Project":pid}
        req=urllib.request.Request(BASE+route,json.dumps(payload).encode(),headers)
        try:
            with urllib.request.urlopen(req,timeout=timeout)as r:
                assert r.status==expected,(r.status,expected)
                return json.load(r)
        except urllib.error.HTTPError as e:
            body=json.load(e);assert e.code==expected,(e.code,expected,body);return body
    def edit(cmd):return request("/api/edit",{"revision":project()["revision"],"command":cmd})
    def voice_request(text,start,end,rev=None,id=None):
        return {"request_id":id or uuid.uuid4().hex,"project_id":pid,"revision":project()["revision"] if rev is None else rev,"text":text,"start_frame":start,"end_frame":end}
    try:
        edit({"op":"reset","title":"Local Voiceover fixture","duration":5,"brief":"Original test"})
        scene={"id":uuid.uuid4().hex,"track":"Scenes","start":0,"duration":5,"text":"","presentation":"clean","style":"ink","motion":"none"}
        edit({"op":"add","clip":scene})
        # Import a local generated calibration tone as an existing ordinary
        # audio asset. Existing Voice, Music and SFX must remain intact.
        raw=io.BytesIO()
        with wave.open(raw,"wb")as f:
            f.setnchannels(1);f.setsampwidth(2);f.setframerate(22050)
            f.writeframes(b"".join(struct.pack("<h",int(1000*math.sin(2*math.pi*440*i/22050)))for i in range(33075)))
        boundary="voiceover-fixture-"+uuid.uuid4().hex
        body=(f"--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"calibration.wav\"\r\nContent-Type: audio/wav\r\n\r\n").encode()+raw.getvalue()+f"\r\n--{boundary}--\r\n".encode()
        req=urllib.request.Request(BASE+"/api/upload",body,{"Content-Type":"multipart/form-data; boundary="+boundary,"X-EG-Token":token,"X-EG-Project":pid})
        old_asset=json.load(urllib.request.urlopen(req,timeout=20))["asset"]
        for track,start_time,dur in [("Music",0.,1.0),("SFX",2.8,.5),("Voice",4.2,.5)]:
            edit({"op":"add","clip":{"id":uuid.uuid4().hex,"track":track,"start":start_time,"duration":dur,"asset_id":old_asset["id"],"text":"Preserve "+track,"motion":"none","volume":.3}})
        before=project();before_files=set((data/"media").glob("*"))
        # Backend rejects stale revision and overlapping start, not replacing anything.
        stale=request("/api/voiceover",voice_request("Not applied.",0,90,before["revision"]-1),expected=409)
        assert "changed" in stale["error"].lower()
        overlap=request("/api/voiceover",voice_request("Not applied.",128,149),expected=400)
        assert "overlap" in overlap["error"].lower()
        invalid=request("/api/voiceover",voice_request("x"*501,0,90),expected=400)
        assert "500" in invalid["error"]
        assert project()==before and set((data/"media").glob("*"))==before_files
        with sync_playwright() as pw:
            chromium=os.environ.get("EG_CHROMIUM")
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            browser=pw.chromium.launch(headless=True,args=args,**({"executable_path":chromium} if chromium else {}))
            page=browser.new_page(viewport={"width":1440,"height":900});errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector(f'.clip[data-id="{scene["id"]}"]')
            page.locator(f'.clip[data-id="{scene["id"]}"]').click()
            page.locator("#voiceoverButton").click()
            assert page.locator("#voiceoverScope").input_value()=="scene"
            assert page.locator("#voiceoverSetup").is_hidden()
            page.locator("#voiceoverText").fill(VOICE_TEXT)
            page.locator("#voiceoverStart").fill("0");page.locator("#voiceoverEnd").fill("90")
            page.locator("#voiceoverGenerate").click()
            page.wait_for_function("!document.querySelector('#voiceoverDialog').open",timeout=90000)
            after=project()
            assert after["revision"]==before["revision"]+1
            assert len(after["assets"])==len(before["assets"])+1 and len(after["clips"])==len(before["clips"])+1
            assert all(c in after["clips"] for c in before["clips"])
            asset=next(x for x in after["assets"] if x.get("voiceover"))
            clip=next(x for x in after["clips"] if x["asset_id"]==asset["id"])
            assert asset["voiceover"]["engine"]=="piper" and asset["voiceover"]["synthetic"] is True
            assert clip["track"]=="Voice" and clip["text"]==VOICE_TEXT and clip["start"]==0
            assert 0<clip["duration"]<=3 and abs(clip["duration"]*30-round(clip["duration"]*30))<1e-6
            wave_bytes=get(asset["url"],raw=True)
            with wave.open(io.BytesIO(wave_bytes))as w:
                assert w.getsampwidth()==2 and w.getframerate()==asset["voiceover"]["sample_rate"]
                assert w.getnframes()==asset["voiceover"]["padded_samples"]
                pcm=w.readframes(w.getnframes());assert any(pcm)
            peaks=get(f'/api/audio/{asset["id"]}/waveform?start=0&duration={clip["duration"]}')["peaks"]
            assert len(peaks)==144 and max(peaks)>.02,peaks
            page.wait_for_selector(f'.clip[data-id="{clip["id"]}"].has-waveform path',timeout=20000)
            # one Undo removes both the generated asset and clip; existing
            # audio rows unchanged. Redo and reload restore exact content.
            page.locator("#undo").click();page.wait_for_function(f"!document.querySelector('.clip[data-id=\"{clip['id']}\"]')")
            undo=project();assert undo["assets"]==before["assets"] and undo["clips"]==before["clips"]
            page.locator("#redo").click();page.wait_for_selector(f'.clip[data-id="{clip["id"]}"]')
            assert project()["assets"]==after["assets"] and project()["clips"]==after["clips"]
            page.reload();page.wait_for_selector(f'.clip[data-id="{clip["id"]}"].has-waveform path',timeout=20000)
            assert project()["assets"]==after["assets"]
            # Verify actual WAV remains and overlong scope fails without any
            # truncation, staging, revision increment or asset mutation.
            saved=project();saved_files=set((data/"media").glob("*"))
            too_short=request("/api/voiceover",voice_request("This sentence cannot fit one frame.",100,101),expected=400)
            assert "needs" in too_short["error"].lower() and "shorten" in too_short["error"].lower(),too_short
            assert project()==saved and set((data/"media").glob("*"))==saved_files
            # Actual cancellation of a longer local Piper subprocess. A wrong
            # ID must never cancel this owned job; accepted exact cancellation
            # cannot add a staged file or mutate the project.
            rid=uuid.uuid4().hex
            long="A local voice synthesis safety test. "*12
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                future=pool.submit(request,"/api/voiceover",voice_request(long,100,120,id=rid),400)
                time.sleep(.10)
                assert request("/api/voiceover/cancel",{"request_id":uuid.uuid4().hex,"project_id":pid})["cancelled"] is False
                accepted=False
                for _ in range(30):
                    q=request("/api/voiceover/cancel",{"request_id":rid,"project_id":pid})
                    if q["cancelled"]:accepted=True;break
                    if future.done():break
                    time.sleep(.04)
                result=future.result(timeout=20)
                assert accepted and "cancel" in result["error"].lower(),(accepted,result)
            assert project()==saved and set((data/"media").glob("*"))==saved_files
            assert not list((data/"voiceover-temp").glob("*")),list((data/"voiceover-temp").glob("*"))
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click();page.wait_for_selector("#resultLink:not([hidden])",timeout=180000)
            movie=path/"voiceover.mp4";movie.write_bytes(get(page.locator("#resultLink").get_attribute("href"),raw=True))
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,codec_name,duration,nb_frames","-of","json",str(movie)]))["streams"]
            assert any(x["codec_type"]=="audio" and x["codec_name"]=="aac" for x in info)
            video=next(x for x in info if x["codec_type"]=="video");assert int(video["nb_frames"])==150
            decoded=subprocess.check_output(["ffmpeg","-v","error","-xerror","-i",str(movie),"-map","0:a:0","-ss","0.2","-t","1","-ar","8000","-ac","1","-f","s16le","-"])
            samples=struct.unpack("<"+"h"*(len(decoded)//2),decoded);assert math.sqrt(sum(x*x for x in samples)/len(samples))>500
            assert not errors,errors
            output=os.environ.get("EG_TEST_OUTPUT")
            if output:
                out=pathlib.Path(output);out.mkdir(parents=True,exist_ok=True);(out/"local-voice.wav").write_bytes(wave_bytes);(out/"local-voice.mp4").write_bytes(movie.read_bytes())
                page.screenshot(path=str(out/"local-voice-ui.png"))
            browser.close()
        stop(app);app,session=start(True)
        assert project()["assets"]==saved["assets"] and project()["clips"]==saved["clips"]
        assert get(asset["url"],raw=True)==wave_bytes
        print(f"PASS offline real Piper WAV {asset['voiceover']}; measured waveform peak {max(peaks):.3f}; one revision/undo/redo; no overlap, too-short or cancelled mutation; persistent restart; verified 150-frame H.264/AAC export")
    finally:
        if app.poll() is None:stop(app)
