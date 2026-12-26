"""Optional full provided Sports dataset + explicit default-duration offline narration.
Uses the actual authorized structured snapshot, no network or game screenshots.
The normal synthetic batch test covers decoded export and rollback.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request,io,wave
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
DATA=pathlib.Path(os.environ["EG_SPORTS_FIXTURE"]).resolve();dataset=json.loads(DATA.read_text())
PORT=int(os.environ.get("EG_TEST_PORT","17975"));BASE=f"http://127.0.0.1:{PORT}"
OUT=pathlib.Path(os.environ.get("EG_TEST_OUTPUT",str(ROOT/"sports-narration-evidence"))).resolve();OUT.mkdir(parents=True,exist_ok=True)
assert os.environ.get("EG_PIPER_BIN") and os.environ.get("EG_PIPER_MODEL")
with tempfile.TemporaryDirectory(prefix="eg-real-sports-narration-") as td:
    data=pathlib.Path(td)/"data"
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    try:
        def get(route,raw=False):
            with urllib.request.urlopen(BASE+route,timeout=10)as r:return r.read() if raw else json.load(r)
        for i in range(120):
            try:s=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("editor unavailable")
        assert s["voiceover"] is True
        def state():return get("/api/state")
        with sync_playwright()as pw:
            args=["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            chromium=os.environ.get("EG_CHROMIUM")
            br=pw.chromium.launch(headless=True,args=args,**({"executable_path":chromium}if chromium else {}))
            p=br.new_page(viewport={"width":1440,"height":900});errors=[];external=[]
            p.on("pageerror",lambda e:errors.append(str(e)));p.on("request",lambda r:external.append(r.url) if not r.url.startswith(BASE) else None)
            p.goto(BASE);p.wait_for_selector("#localDesign")
            p.locator("#localDesign").select_option("sports");p.wait_for_selector("#sportsDatasetDialog[open]")
            assert p.locator("#duration").input_value()=="45"
            p.locator("#sportsDatasetFile").set_input_files(str(DATA));p.wait_for_function("document.querySelectorAll('#sportsMediaMap select').length>0")
            p.locator("#sportsApplyDataset").click();p.wait_for_function("!document.querySelector('#sportsDatasetDialog').open")
            assert p.locator("#duration").input_value()=="45"
            before_seq=max((e["seq"]for e in state()["events"]),default=0)
            p.locator("#run").click()
            for _ in range(300):
                st=state();events=[e for e in st["events"] if e["seq"]>before_seq]
                if events and not st["running"]:break
                time.sleep(.1)
            else:raise RuntimeError("sports theme generation did not finish")
            assert not any(e["phase"]=="failed"for e in events),events[-5:]
            project=st["project"];scenes=sorted((c for c in project["clips"]if c["track"]=="Scenes"),key=lambda c:c["start"])
            assert project["duration"]==45 and project["sports_dataset"]==dataset
            assert len(scenes)==10 and all(c.get("narration")for c in scenes)
            print("Actual default scene scripts:",flush=True)
            for c in scenes:print(c["start"],c["duration"],c["narration"],flush=True)
            (OUT/"sports-before.json").write_text(json.dumps(project,indent=2))
            before_files=set((data/"media").glob("*"))
            p.locator("#voiceoverButton").click()
            assert p.locator("#voiceoverBatch").is_enabled() and "10" in p.locator("#voiceoverBatch").inner_text()
            p.locator("#voiceoverScriptsDetails summary").click()
            for c in scenes:assert c["narration"] in p.locator("#voiceoverScripts").inner_text()
            p.locator("#voiceoverBatch").click()
            seen=set();done=False
            for _ in range(400):
                if not p.locator("#voiceoverDialog").evaluate("d=>d.open"):done=True;break
                status=p.locator("#voiceoverStatus").inner_text()
                if status not in seen:print("Progress:",status,flush=True);seen.add(status)
                if p.locator("#voiceoverStatus").evaluate("e=>e.classList.contains('error')"):
                    fail=state()["project"]
                    assert fail==project and before_files==set((data/"media").glob("*"))
                    assert not list((data/"voiceover-temp").glob("*"))
                    p.screenshot(path=str(OUT/"sports-batch-refusal.png"))
                    print("CLEAN REFUSAL:",status,flush=True)
                    raise RuntimeError(status)
                time.sleep(.5)
            assert done,"batch did not finish in time"
            after=state()["project"]
            voices=sorted((c for c in after["clips"]if c["track"]=="Voice"),key=lambda c:c["start"])
            assert after["revision"]==project["revision"]+1 and len(voices)==len(scenes)==10
            assert len(after["assets"])==len(project["assets"])+10
            assert [v["text"]for v in voices]==[c["narration"]for c in scenes]
            assert [v["start"]for v in voices]==[c["start"]for c in scenes]
            assert all(v["duration"]<=c["duration"]+1e-6 for v,c in zip(voices,scenes))
            report=[]
            for i,(v,c)in enumerate(zip(voices,scenes)):
                a=next(a for a in after["assets"] if a["id"]==v["asset_id"]);meta=a["voiceover"]
                assert meta["synthetic"] and meta["engine"]=="piper"
                raw=get(a["url"],raw=True)
                with wave.open(io.BytesIO(raw))as w:assert w.getnframes()==meta["padded_samples"] and w.getsampwidth()==2
                peak=max(get(f'/api/audio/{a["id"]}/waveform?start=0&duration={v["duration"]}')["peaks"])
                assert peak>.02
                report.append({"scene":i+1,"title":c["text"],"start":c["start"],"available":c["duration"],"voice_duration":v["duration"],"sample_rate":meta["sample_rate"],"waveform_peak":peak,"script":v["text"]})
                (OUT/f"scene-{i+1:02}.wav").write_bytes(raw)
            p.reload();p.wait_for_selector(f'.clip[data-id="{voices[0]["id"]}"].has-waveform path',timeout=20000)
            assert state()["project"]==after
            p.screenshot(path=str(OUT/"sports-theme-narrated.png"))
            (OUT/"sports-narrated-project.json").write_text(json.dumps(after,indent=2));(OUT/"sports-narration-report.json").write_text(json.dumps(report,indent=2))
            assert not errors and not external,(errors,external)
            print("PASS exact actual supplied seven-card Sports dataset -> default 45s/10 scene layout -> explicit local batch narration, all 10 actual WAVs and waveforms, one atomic revision, exact scripts/scene bounds, reload, no external network",flush=True)
            for row in report:print(row["scene"],row["voice_duration"],"/",row["available"],row["title"],flush=True)
            br.close()
    finally:
        app.terminate()
        try:app.wait(8)
        except subprocess.TimeoutExpired:app.kill();app.wait()
