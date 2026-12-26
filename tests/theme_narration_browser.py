"""Actual offline Piper batch narration of saved original Scene scripts.

Does not call a provider or fetch data. Theme generation is tested separately;
this exercises its exact Scene narration metadata contract through real UI,
WAV synthesis, atomic history, cancellation, stale context and decoded export.
"""
import concurrent.futures,io,json,math,os,pathlib,struct,subprocess,tempfile,time,urllib.error,urllib.request,uuid,wave
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu")))
PORT=int(os.environ.get("EG_TEST_PORT","17975"));BASE=f"http://127.0.0.1:{PORT}"
assert os.environ.get("EG_PIPER_BIN") and os.environ.get("EG_PIPER_MODEL"),"Configure actual local English Piper first."
SCRIPTS=["This card has eighty passing.","This card has ninety finishing.","Pick the role you need."]
with tempfile.TemporaryDirectory(prefix="eg-batch-narration-") as td:
    path=pathlib.Path(td);data=path/"data"
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    try:
        for _ in range(120):
            try:session=json.load(urllib.request.urlopen(BASE+"/api/session",timeout=3));break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("editor unavailable")
        assert session.get("voiceover") is True
        def get(route,raw=False):
            with urllib.request.urlopen(BASE+route,timeout=10)as r:return r.read() if raw else json.load(r)
        def project():return get("/api/state")["project"]
        pid=get("/api/state")["project_id"];token=session["token"]
        def req(route,payload,expected=200,timeout=210):
            h={"Content-Type":"application/json","X-EG-Token":token,"X-EG-Project":pid}
            try:
                with urllib.request.urlopen(urllib.request.Request(BASE+route,json.dumps(payload).encode(),h),timeout=timeout)as r:
                    assert r.status==expected,(r.status,expected);return json.load(r)
            except urllib.error.HTTPError as e:
                body=json.load(e);assert e.code==expected,(e.code,expected,body);return body
        def edit(cmd):return req("/api/edit",{"revision":project()["revision"],"command":cmd})
        def batch(rev=None,id=None):return {"request_id":id or uuid.uuid4().hex,"project_id":pid,"revision":project()["revision"] if rev is None else rev}
        def files():return set((data/"media").glob("*"))
        edit({"op":"reset","title":"Original scripted sports fixture","duration":6,"brief":"Supplied synthetic comparison data"})
        missing=req("/api/voiceover/scenes",batch(),400);assert "no Scene narration" in missing["error"]
        scenes=[]
        for i,text in enumerate(SCRIPTS):
            c={"id":uuid.uuid4().hex,"track":"Scenes","start":i*2,"duration":2,"text":f"Original scene {i+1}","narration":text,"presentation":"clean","style":"ink","motion":"none"}
            edit({"op":"add","clip":c});scenes.append(c)
        # Existing Music and SFX survive; generated batch never touches them.
        raw=io.BytesIO()
        with wave.open(raw,"wb")as f:
            f.setnchannels(1);f.setsampwidth(2);f.setframerate(22050)
            f.writeframes(b"".join(struct.pack("<h",int(800*math.sin(2*math.pi*440*i/22050)))for i in range(22050)))
        delim="eg-batch-"+uuid.uuid4().hex
        body=(f"--{delim}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"calibration.wav\"\r\nContent-Type: audio/wav\r\n\r\n").encode()+raw.getvalue()+f"\r\n--{delim}--\r\n".encode()
        h={"Content-Type":"multipart/form-data; boundary="+delim,"X-EG-Token":token,"X-EG-Project":pid}
        old=json.load(urllib.request.urlopen(urllib.request.Request(BASE+"/api/upload",body,h),timeout=20))["asset"]
        for track,t in [("Music",0),("SFX",3)]:
            edit({"op":"add","clip":{"id":uuid.uuid4().hex,"track":track,"start":t,"duration":.5,"text":"Preserve "+track,"asset_id":old["id"],"volume":.2,"motion":"none"}})
        before=project()
        assert [c["narration"] for c in before["clips"] if c["track"]=="Scenes"]==SCRIPTS
        assert "changed" in req("/api/voiceover/scenes",batch(before["revision"]-1),409)["error"].lower()
        with sync_playwright()as pw:
            chromium=os.environ.get("EG_CHROMIUM")
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            br=pw.chromium.launch(headless=True,args=args,**({"executable_path":chromium}if chromium else {}))
            page=br.new_page(viewport={"width":1440,"height":900});errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector(f'.clip[data-id="{scenes[0]["id"]}"]')
            page.locator("#voiceoverButton").click()
            assert page.locator("#voiceoverBatch").is_enabled()
            assert "3" in page.locator("#voiceoverBatch").inner_text()
            page.locator("#voiceoverScriptsDetails summary").click()
            for text in SCRIPTS:assert text in page.locator("#voiceoverScripts").inner_text()
            page.locator("#voiceoverBatch").click()
            page.wait_for_function("!document.querySelector('#voiceoverDialog').open",timeout=195000)
            after=project()
            assert after["revision"]==before["revision"]+1
            assert len(after["assets"])==len(before["assets"])+3 and len(after["clips"])==len(before["clips"])+3
            assert all(c in after["clips"]for c in before["clips"])
            voices=sorted([c for c in after["clips"]if c["track"]=="Voice"],key=lambda c:c["start"])
            assert [c["text"]for c in voices]==SCRIPTS and [c["start"]for c in voices]==[0.,2.,4.]
            assert all(0<c["duration"]<=2 and abs(c["duration"]*30-round(c["duration"]*30))<1e-6 for c in voices)
            for c in voices:
                a=next(a for a in after["assets"]if a["id"]==c["asset_id"])
                assert a["voiceover"]["synthetic"] and a["voiceover"]["engine"]=="piper"
                with wave.open(io.BytesIO(get(a["url"],raw=True)))as w:
                    assert w.getnframes()==a["voiceover"]["padded_samples"] and w.getsampwidth()==2
                peaks=get(f'/api/audio/{a["id"]}/waveform?start=0&duration={c["duration"]}')["peaks"]
                assert max(peaks)>.02
                page.wait_for_selector(f'.clip[data-id="{c["id"]}"].has-waveform path',timeout=15000)
            # Batch refusal if existing speech is present; single undo removes all generated clips/assets.
            saved_files=files();err=req("/api/voiceover/scenes",batch(),400)
            assert "existing Voice" in err["error"] and project()==after and files()==saved_files
            page.locator("#undo").click();page.wait_for_function("document.querySelectorAll('.clip.has-waveform').length<=2")
            assert project()["assets"]==before["assets"] and project()["clips"]==before["clips"]
            page.locator("#redo").click();page.wait_for_selector(f'.clip[data-id="{voices[-1]["id"]}"]')
            assert project()["assets"]==after["assets"] and project()["clips"]==after["clips"]
            page.reload();page.wait_for_selector(f'.clip[data-id="{voices[-1]["id"]}"].has-waveform path',timeout=20000)
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_selector("#resultLink:not([hidden])",timeout=180000)
            outpath=path/"batch.mp4";outpath.write_bytes(get(page.locator("#resultLink").get_attribute("href"),raw=True))
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,codec_name,duration,nb_frames","-of","json",str(outpath)]))["streams"]
            assert next(x for x in info if x["codec_type"]=="video")["nb_frames"]=="180"
            assert next(x for x in info if x["codec_type"]=="audio")["codec_name"]=="aac"
            for t in (.1,2.1,4.1):
                raw=subprocess.check_output(["ffmpeg","-v","error","-xerror","-i",str(outpath),"-map","0:a:0","-ss",str(t),"-t","0.65","-ar","8000","-ac","1","-f","s16le","-"])
                sample=struct.unpack("<"+"h"*(len(raw)//2),raw);assert math.sqrt(sum(x*x for x in sample)/len(sample))>500
            evidence=os.environ.get("EG_TEST_OUTPUT")
            if evidence:
                out=pathlib.Path(evidence);out.mkdir(parents=True,exist_ok=True);(out/"theme-narration.mp4").write_bytes(outpath.read_bytes())
                page.screenshot(path=str(out/"theme-narration-ui.png"))
            assert not errors,errors;br.close()
        # After the export, undo the batch. Media bytes remain available for
        # redo, so compare file sets before/after each failed attempt.
        req("/api/history/undo",{});assert project()["clips"]==before["clips"]
        # Make later cue too short deliberately. Earlier cue synthesis stages a
        # real file but complete batch must roll back all staged files.
        original=next(c for c in project()["clips"]if c["id"]==scenes[1]["id"])
        bad={**original,"duration":.1,"narration":"This supplied sentence cannot fit within one tenth of a second."}
        edit({"op":"update","clip":bad});baseline=project();baseline_files=files()
        err=req("/api/voiceover/scenes",batch(),400)
        assert "Scene 2" in err["error"] and "needs" in err["error"] and "No Voice clips" in err["error"],err
        assert project()==baseline and files()==baseline_files
        edit({"op":"update","clip":original})
        # Cancel exact active batch after at least one completed/staged cue.
        baseline=project();baseline_files=files();rid=uuid.uuid4().hex
        with concurrent.futures.ThreadPoolExecutor(max_workers=1)as pool:
            job=pool.submit(req,"/api/voiceover/scenes",batch(id=rid),400)
            progress=None
            for _ in range(120):
                q=req("/api/voiceover/progress",{"request_id":rid,"project_id":pid})
                if q.get("completed",0)>=1 and q.get("active"):progress=q;break
                if job.done():break
                time.sleep(.1)
            assert progress and progress["total"]==3,progress
            assert req("/api/voiceover/cancel",{"request_id":uuid.uuid4().hex,"project_id":pid})["cancelled"] is False
            assert req("/api/voiceover/cancel",{"request_id":rid,"project_id":pid})["cancelled"] is True
            result=job.result(timeout=24);assert "cancel" in result["error"].lower(),result
        assert project()==baseline and files()==baseline_files
        assert not list((data/"voiceover-temp").glob("*"))
        # Change a normal project edit while a second batch is running.
        rid=uuid.uuid4().hex
        with concurrent.futures.ThreadPoolExecutor(max_workers=1)as pool:
            job=pool.submit(req,"/api/voiceover/scenes",batch(id=rid),409)
            for _ in range(120):
                q=req("/api/voiceover/progress",{"request_id":rid,"project_id":pid})
                if q.get("completed",0)>=1:break
                if job.done():break
                time.sleep(.1)
            else:raise AssertionError("batch progress unavailable")
            assert q.get("active")and q.get("completed",0)>=1,q
            music=next(c for c in project()["clips"]if c["track"]=="Music")
            edit({"op":"update","clip":{**music,"volume":.25}})
            changed=project()
            result=job.result(timeout=120);assert "changed" in result["error"].lower(),result
        assert project()==changed and files()==baseline_files and not list((data/"voiceover-temp").glob("*"))
        print("PASS real offline Piper scene batch: exact 3 scripts and frames, visible waveforms, atomic single undo/redo, existing audio preserved, reload, 180-frame H.264/AAC export, later-scene overlong rollback, progress/cancel/stale after staged output all leave no extra media or partial commit")
    finally:
        app.terminate()
        try:app.wait(8)
        except subprocess.TimeoutExpired:app.kill();app.wait()
