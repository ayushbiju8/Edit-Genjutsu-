"""Actual native Reference Edit optional raw-frame matte A/B export.
Original synthetic imagery and non-musical independent calibration tones only.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request,urllib.error
import numpy as np
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=os.environ.get("EG_TEST_PORT","17997");BASE=f"http://127.0.0.1:{PORT}";FPS=30
COLORS=[(190,42,47),(42,175,62),(55,75,200)]
def ff(*args):
    return subprocess.check_output(["ffmpeg","-hide_banner","-v","error","-threads","2",*map(str,args)],timeout=120)
def generate_fixture(path,w,h,n,tone,is_raw):
    proc=subprocess.Popen(["ffmpeg","-v","error","-y","-f","rawvideo","-pix_fmt","rgb24","-s",f"{w}x{h}","-r","30","-i","-","-f","lavfi","-i",f"sine=f={tone}:d={n/FPS}","-c:v","libx264","-threads","2","-crf","15","-pix_fmt","yuv420p","-c:a","aac","-shortest",str(path)],stdin=subprocess.PIPE)
    try:
        for i in range(n):
            color=COLORS[(i//30)%3] if is_raw else [(235,184,45),(170,49,205),(45,192,177)][(i//20)%3]
            im=Image.new("RGB",(w,h),color);d=ImageDraw.Draw(im)
            x=int(w*(.18+.64*(i%30)/29));d.rectangle((x-w//20,h//3,x+w//20,2*h//3),fill="#ece8c0")
            # Distinct source corner patches with full contained view.
            if is_raw:
                for x,y,col in [(0,0,"#eeeeee"),(w-20,0,"#44dc88"),(0,h-20,"#f6d147"),(w-20,h-20,"#48a2ef")]:
                    d.rectangle((x,y,x+19,y+19),fill=col)
            proc.stdin.write(im.tobytes())
        proc.stdin.close();assert proc.wait(timeout=60)==0
    finally:
        if proc.poll() is None:proc.kill();proc.wait()
def clean_tracks(p):
    # Exact source selection/timing/grade/geometry/audio schedule, excluding
    # fresh clip/derived audio IDs and the one explicitly requested backdrop.
    result=[]
    for c in p["clips"]:
        d=json.loads(json.dumps(c));d.pop("id")
        if d["track"]=="Voice":d["asset_id"]="raw-original-audio"
        d["effects"].pop("ambient",None);result.append(d)
    return result
with tempfile.TemporaryDirectory(prefix="eg-ref-matte-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";raw=root/"raw-landscape.mp4";ref=root/"reference-portrait.mp4"
    generate_fixture(raw,640,360,240,411,True);generate_fixture(ref,360,640,180,871,False)
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=PORT),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None):
        headers={} if body is None else {"Content-Type":"application/json","X-EG-Token":token}
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,None if body is None else json.dumps(body).encode(),headers),timeout=30))
    def state():return req("/api/state")
    def reject(path,body):
        try:req(path,body);raise AssertionError("expected rejection")
        except urllib.error.HTTPError as e:assert e.code==400,(e.code,e.read())
    def wait_job(page,old):
        seq=max([e["seq"] for e in old["events"]] or [0])
        for _ in range(240):
            page.wait_for_timeout(250);s=state();events=[e for e in s["events"] if e["seq"]>seq]
            if events and not s["running"]:break
        else:raise AssertionError("reference job timed out")
        assert not any(e["phase"]=="failed" for e in events),events
        page.wait_for_function("(r)=>!document.querySelector('#export').disabled&&document.querySelector('#revision').textContent.startsWith('r'+r+' ')",arg=s["revision"],timeout=20000)
        return s["project"],events
    try:
        for _ in range(100):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("server startup")
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outbound=[]
            page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:outbound.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files([str(raw),str(ref)])
            for _ in range(160):
                if len(state()["project"]["assets"])==2:break
                page.wait_for_timeout(100)
            else:raise AssertionError("local videos not imported")
            # Saved 5-second project is an actual supported native duration.
            req("/api/edit",{"revision":state()["project"]["revision"],"command":{"op":"reset","title":"Reference matte test","duration":5,"brief":"hard cuts"}})
            page.reload();page.wait_for_function("document.querySelector('#duration').value==='5'")
            assets={a["name"]:a for a in state()["project"]["assets"]};raw_id=assets[raw.name]["id"]
            reject("/api/generate",{"brief":"ordinary edit","provider":"local","duration":5,"reference_soft_backdrop":True})
            page.locator("#localDesign").select_option("reference_edit")
            page.locator("#referenceAsset").select_option(assets[ref.name]["id"])
            page.locator("#referenceRaw").select_option(raw_id)
            page.locator("#referenceAuthorized").check()
            assert page.locator("#referencePreserveAudio").is_checked() and not page.locator("#referenceSoftBackdrop").is_checked()
            page.locator("#brief").fill("hard cuts")
            projects=[];movies=[]
            for enabled in (False,True):
                if enabled:page.locator("#referenceSoftBackdrop").check()
                old=state()
                with page.expect_response(lambda r:r.url==BASE+"/api/generate") as generation:page.locator("#run").click()
                assert generation.value.ok,generation.value.text()
                payload=generation.value.request.post_data_json
                assert payload.get("reference_soft_backdrop",False)==enabled and payload["preserve_original_audio"] is True
                p,events=wait_job(page,old);projects.append(p)
                media=[c for c in p["clips"] if c["track"]=="Media"];voices=[c for c in p["clips"] if c["track"]=="Voice"]
                assert media and voices and all(c["asset_id"]==raw_id and c["effects"]["fit"]=="contain" and c["effects"].get("ambient",False)==enabled for c in media)
                assert all(c["asset_id"]!=assets[ref.name]["id"] for c in p["clips"])
                assert all(not c["effects"].get("ambient",False) for c in p["clips"] if c["track"]!="Media")
                assert any("User-enabled soft raw-frame backdrop" in e["message"] for e in events)==enabled
                assert (p["width"],p["height"],p["duration"])==(1080,1920,5)
                page.locator("#exportQuality").select_option("720p")
                with page.expect_response(lambda r:"/finish" in r.url and "/api/export/" in r.url,timeout=240000) as finish:page.locator("#export").click()
                assert finish.value.ok,finish.value.text();out=finish.value.json();assert out["frames"]==150
                movies.append(data/out["url"].lstrip("/"))
                page.wait_for_function("!document.querySelector('#export').disabled",timeout=20000)
            assert clean_tracks(projects[0])==clean_tracks(projects[1]),"source/timing/audio/grade changed with matte"
            def video_region(path,filter,w,h):
                a=np.frombuffer(ff("-i",path,"-vf",filter,"-an","-pix_fmt","rgb24","-f","rawvideo","-"),dtype=np.uint8)
                assert a.size==150*w*h*3
                return a.reshape(150,h,w,3).astype(np.int16)
            # H.264 compression may differ in the sharp crop; compare every
            # center frame across exports, not a reconstructed timeline.
            off,on=[video_region(m,"crop=600:280:60:500,scale=128:64",128,64) for m in movies]
            mae=np.mean(abs(off-on),axis=(1,2,3))
            assert float(mae.max())<4,(mae.max(),mae.mean())
            bar_off,bar_on=[video_region(m,"crop=20:20:350:100",20,20).mean(axis=(1,2)) for m in movies]
            assert float(bar_off.max())<30 and float(bar_on.max())<120 and float(np.mean(abs(bar_on-bar_off)))>15
            # Every matte frame's dominant channel follows its actual selected
            # original raw frame, not the unrelated reference's colors.
            for i in range(150):
                c=next(c for c in projects[1]["clips"] if c["track"]=="Media" and c["start"]-1e-7<=i/FPS<c["start"]+c["duration"]-1e-7)
                index=round((c["source_in"]+i/FPS-c["start"])*FPS)
                assert np.argmax(bar_on[i])==(index//30)%3,(i,index,bar_on[i])
            audios=[np.frombuffer(ff("-i",m,"-vn","-ac",1,"-ar",48000,"-f","s16le","-"),dtype="<i2").astype(np.float64) for m in movies]
            n=min(map(len,audios));cor=float(np.corrcoef(audios[0][:n],audios[1][:n])[0,1]);assert cor>.999
            assert np.sqrt(np.mean(audios[1]**2))>100
            # UI project switch clears opt-in.
            created=req("/api/projects",{"label":"Separate local project"})
            assert state()["project_id"]==created["id"]
            page.wait_for_function("(id)=>document.querySelector('#projectPicker').value===id&&!document.querySelector('#referenceSoftBackdrop').checked",arg=created["id"],timeout=20000)
            assert not errors,errors
            assert not outbound,outbound
            print(json.dumps({"status":"PASS","native_generations":2,"decoded_frames_each":150,"foreground_mean_MAE":float(mae.mean()),"foreground_max_frame_MAE":float(mae.max()),"bar_mean_change":float(np.mean(abs(bar_on-bar_off))),"all_matte_frames_match_raw_source":True,"audio_corr":cor,"default_off_and_project_reset":True,"source_timing_exact":True}))
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
