"""Actual native export and browser Creative Review with original audio fixtures."""
import json, math, os, pathlib, socket, struct, subprocess, tempfile, time, urllib.request, uuid, wave
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
with socket.socket() as sock:
    sock.bind(("127.0.0.1",0))
    PORT=os.environ.get("EG_TEST_PORT",str(sock.getsockname()[1]))
BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-final-audio-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";tone=root/"tone.wav";quiet=root/"quiet.wav";over=root/"over.wav"
    for path,amplitude in ((tone,.45),(quiet,.0002),(over,.98)):
        with wave.open(str(path),'wb') as w:
            w.setnchannels(1);w.setsampwidth(2);w.setframerate(16000)
            w.writeframes(struct.pack('<16000h',*(round(32767*amplitude*math.sin(2*math.pi*1000*n/16000)) for n in range(16000))))
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=PORT),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None):
        headers={"Cache-Control":"no-cache"} if body is None else {"X-EG-Token":token,"Content-Type":"application/json"}
        payload=None if body is None else json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,payload,headers),timeout=40))
    def state():
        # Read the fixture project from the same durable native workspace;
        # browser still independently verifies the current revision.
        return json.loads((data/"projects/00000000000000000000000000000001.json").read_text())
    def edit(c):
        return req("/api/edit",{"revision":state()["project"]["revision"],"command":c})
    def clip(track,**kw):return dict(id=uuid.uuid4().hex,track=track,start=0,duration=1,motion="none",**kw)
    try:
        for _ in range(100):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("server startup")
        with sync_playwright() as pw:
            opt={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1366,"height":768})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files([str(tone),str(quiet),str(over)])
            for _ in range(200):
                if len(state()["project"]["assets"])==3:break
                page.wait_for_timeout(100)
            else:raise AssertionError("asset imports incomplete")
            ids={x["name"]:x["id"] for x in state()["project"]["assets"]}
            for mode,filename,gain,expected in [('none',None,None,False),('active',tone.name,1.,True),
              ('muted',tone.name,0.,False),('quiet',quiet.name,1.,True),('headroom',over.name,1.,True)]:
                edit({"op":"reset","title":mode,"duration":1,"brief":"Original fixture"})
                edit({"op":"add","clip":clip("Scenes",presentation="clean",layout="hero",style="ink",text="Original")})
                if filename:edit({"op":"add","clip":clip("Voice",asset_id=ids[filename],volume=gain)})
                current=state()["project"]
                page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ')&&!document.querySelector('#export').disabled",arg=current["revision"],timeout=20000)
                page.locator("#exportQuality").select_option("720p")
                with page.expect_response(lambda r:"/finish" in r.url and "/api/export/" in r.url,timeout=240000) as response:
                    with page.expect_response(lambda r:r.url==BASE+"/api/export" and r.request.method=="POST",timeout=15000) as started:
                        page.locator("#export").click()
                    assert started.value.ok,started.value.text()
                    print("Export started",mode,started.value.text(),flush=True)
                result=response.value.json();assert response.value.ok,result
                page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=10000)
                audit=result['audio_quality'];adv=result['audio_advisories']
                assert audit['scheduled_audible_audio']==expected
                if mode=='none':
                    assert audit['status']=='no_audio_stream' and not adv
                else:
                    assert audit['status']=='measured' and abs(audit['duration_delta_seconds'])<.101
                    if mode in ('active','headroom'):assert audit['active_windows']>=4 and audit['sample_peak_linear']>0.2
                    else:
                        assert audit['active_windows']==0 and audit['near_silent_windows']>=4
                        assert bool(adv)==expected
                page.locator("#creativeReview summary").click()
                text=page.locator("#creativeReview").text_content()
                assert "Decoded audio" in text
                if mode!='none':assert 'not true peak or LUFS' in text
                assert (data/result["url"].lstrip("/")).is_file()
                assert state()["project"]["revision"]==current["revision"]
                print('PASS',mode,audit,adv,flush=True)
            assert not errors,errors
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
