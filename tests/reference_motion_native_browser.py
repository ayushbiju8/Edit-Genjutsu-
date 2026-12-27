"""Original same-lag motion fixture and native no-motion A/B timeline QA.

Run --fixtures-only to create the source videos/manifest without browser work.
Default uses actual native import/analyze/generate, not a manual timeline.
No export/render is performed here; full decoded export is a separate future QA.
"""
import argparse,hashlib,json,os,subprocess,time
import numpy as np
from playwright.sync_api import sync_playwright
import reference_edit_browser as fixture
fixture.PORT=int(os.environ.get("EG_TEST_PORT","17998"))
fixture.BASE=f"http://127.0.0.1:{fixture.PORT}"
ROOT=fixture.ROOT; RAW=fixture.RAW_PATH; REF=ROOT/"original-coherent-pan-reference.mp4"
SR=8; W=192; H=108; FPS=fixture.FPS

def make_motion_video(path,seconds,reference):
    """Independent original random textures and a two-sample-grid-pixel pan
    per 1/8s; raw alternates four seconds stationary/already mobile. Original
    source is 8fps; app may contain it on native 30fps timeline."""
    rng=np.random.default_rng(728 if reference else 931)
    textures=rng.integers(32,224,(4,48,128),dtype=np.uint8)
    palette=np.array([[30,-15,-15],[-15,30,-15],[-15,-15,30],[25,25,-30]])
    rgb=path.with_suffix(".rgb");wav=path.with_suffix(".wav")
    phase=0
    with rgb.open("wb") as f:
        for n in range(seconds*SR):
            stage=n//(2*SR) if reference else n//(4*SR)
            if reference:
                phase=(n% (2*SR))*2
                cols=(np.arange(48)+phase)%128
                tile=textures[stage%4,:,cols].T
                img=np.clip(tile[:,:,None].astype(np.int16)+palette[stage%4],0,255).astype(np.uint8)
            else:
                # Alternate stable and mobile, retaining camera pose when
                # entering a still block. Raw is one continuous source.
                if stage%2==1:phase+=2
                cols=(np.arange(48)+phase)%128
                tile=textures[0,:,cols].T
                img=np.repeat(tile[:,:,None],3,axis=2)
            # Pixel-aligned horizontal motion, nearest expansion. The native
            # area resize returns the same 48-column lag on both assets.
            img=img[np.floor(np.arange(H)*48/H).astype(int)[:,None],np.arange(W)//4]
            if not reference:
                # Small source frame fingerprint outside the central region.
                # No actual user identity, and <2% of the frame is occupied.
                for bit in range(8):
                    img[H-9:H-3,8+bit*4:12+bit*4]=245 if (n>>bit)&1 else 12
            f.write(img.tobytes())
    t=np.arange(seconds*fixture.RATE)/fixture.RATE
    # Independent original technical signals, not a song or soundtrack.
    y=.12*np.sin(2*np.pi*(310 if reference else 205)*t+(0 if reference else 2*np.pi*1.85*t*t))
    fixture.write_wav(wav,y)
    fixture.ff("-y","-f","rawvideo","-pix_fmt","rgb24","-s",f"{W}x{H}","-r",SR,"-i",rgb,"-i",wav,
               "-c:v","libx264","-crf","0","-pix_fmt","yuv420p","-threads","1","-c:a","aac","-b:a","128k","-t",seconds,path)
    rgb.unlink();wav.unlink()

def fixtures():
    make_motion_video(REF,8,True);make_motion_video(RAW,fixture.RAWSEC,False)
    hashes={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in (REF,RAW)}
    (ROOT/"motion-fixture-manifest.json").write_text(json.dumps(dict(hashes=hashes,sampling_fps=SR,grid_side=48,
        known_translation_pixels_per_sample=2,raw_block_seconds=4,raw_stable_blocks="even",raw_mobile_blocks="odd"),indent=2))
    return hashes

def clips(project):
    return fixture.tr(project,"Media")

def motion_keys(clip):
    return [k for k in clip["keyframes"] if k["property"]=="scale"]

def verify_motion(project):
    ms=clips(project);scenes=fixture.tr(project,"Scenes");stable=mobile=animated=0
    for i,(c,s) in enumerate(zip(ms,scenes)):
        core_source=c["source_in"]+(s["start"]-c["start"])
        window_start=core_source+(s["duration"]-1)/2;window_end=window_start+1
        stage=int(window_start//4)
        homogeneous=s["duration"]>=1 and int((window_end-1e-7)//4)==stage
        keys=motion_keys(c)
        if homogeneous:
            if stage%2==0:stable+=1
            else:mobile+=1;assert not keys,("already moving core",i,keys)
        if not keys:continue
        animated+=1
        assert homogeneous and stage%2==0,("unreliable or moving core animated",i,keys)
        assert all(.94<=k["value"]<=1. for k in keys)
        assert all(a["value"]<=b["value"] and a["frame"]<b["frame"] for a,b in zip(keys,keys[1:]))
        incoming=fixture.frame(s["start"]-c["start"])
        outgoing=fixture.frame(scenes[i+1]["start"]-ms[i+1]["start"]) if i+1<len(ms) else 0
        last=fixture.frame(c["duration"])-1
        assert keys[0]["frame"]==0 and keys[-1]["frame"]==last
        if incoming:assert keys[1]["frame"]==incoming and keys[1]["value"]==keys[0]["value"]
        if outgoing:assert keys[-2]["frame"]==last-outgoing and keys[-2]["value"]==keys[-1]["value"]
    assert stable>=1 and mobile>=1 and animated>=1,(stable,mobile,animated)
    return dict(stable_sample_windows=stable,mobile_sample_windows=mobile,animated_raw_shots=animated)

def normalized(project):
    # Independently compare exact visible/source/audio timing, fade/effects,
    # opacity and native keyframes except for the scale under test.
    result=[]
    for c in project["clips"]:
        x={k:v for k,v in c.items() if k!="id"}
        if c["track"]=="Voice":x["asset_id"]="own-derived-raw-wav"
        x["keyframes"]=[k for k in x["keyframes"] if k["property"]!="scale"]
        result.append(x)
    return result

def run():
    hashes=fixtures()
    env=dict(os.environ,EG_DATA=str(fixture.DATA),EG_PORT=str(fixture.PORT),EG_OPEN_BROWSER="0")
    for k in list(env):
        if k.startswith("EG_ACTION_") or k in {"EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_ELEVENLABS_API_KEY","EG_ALLOW_MCP"}:
            env.pop(k,None)
    log=(ROOT/"native-motion.log").open("w")
    app=subprocess.Popen([fixture.BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
    try:
        for _ in range(150):
            try:fixture.TOKEN=fixture.req("/api/session",context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("native app unavailable")
        with sync_playwright() as pw:
            opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(fixture.BASE+"/") else None)
            page.goto(fixture.BASE);page.locator("#import").set_input_files([str(REF),str(RAW)])
            for _ in range(200):
                page.wait_for_timeout(200);p=fixture.state()["project"]
                if len(p["assets"])==2:break
            else:raise AssertionError("native import timeout")
            assets={a["name"]:a for a in p["assets"]};raw=assets[RAW.name];ref=assets[REF.name]
            page.locator("#duration").select_option("15");page.locator("#localDesign").select_option("reference_edit")
            page.locator("#referenceAsset").select_option(ref["id"]);page.locator("#referenceRaw").select_option(raw["id"])
            page.locator("#referencePreserveAudio").check();page.locator("#referenceAuthorized").check()
            before=fixture.state()
            with page.expect_response("**/api/reference/analyze",timeout=120000) as analyzed:page.locator("#referenceAnalyze").click()
            ar=analyzed.value;assert ar.ok,(ar.status,ar.text())
            profile=ar.json()["profile"];m=profile["motion"]
            assert m["median"]>=.14 and m["p75"]>=.22 and m["usable_pairs"]>=4
            assert fixture.state()["project"]==before["project"]
            outputs=[]
            for brief,label in [("Original synthetic motion comparison","motion"),("Original synthetic motion comparison. No zoom.","optout")]:
                page.locator("#brief").fill(brief)
                if not page.locator("#referenceAuthorized").is_checked():page.locator("#referenceAuthorized").check()
                before=fixture.state()
                with page.expect_request("**/api/generate") as sent:page.locator("#run").click()
                assert sent.value.post_data_json["preserve_original_audio"]
                p,events=fixture.wait_job(page,before)
                metrics=fixture.check_project(p,raw,ref,profile,True)
                if label=="motion":metrics.update(verify_motion(p))
                else:assert all(not motion_keys(c) for c in clips(p))
                assert all(c.get("asset_id")!=ref["id"] for c in p["clips"])
                (ROOT/(label+"-project.json")).write_text(json.dumps(p,indent=2))
                (ROOT/(label+"-metrics.json")).write_text(json.dumps(metrics,indent=2))
                page.screenshot(path=str(ROOT/(label+"-editor.png")))
                outputs.append(p);print(label,metrics,flush=True)
            assert normalized(outputs[0])==normalized(outputs[1]),"Motion opt-out changed canonical source/audio timeline"
            assert not errors and not outside,(errors,outside)
            browser.close()
            print("PASS native same-lag local-shot motion and framing opt-out",ROOT,flush=True)
    finally:
        app.terminate()
        try:app.wait(10)
        except subprocess.TimeoutExpired:app.kill();app.wait()
        log.close()
    assert all(hashlib.sha256(p.read_bytes()).hexdigest()==hashes[p.name] for p in (REF,RAW))

if __name__=="__main__":
    parser=argparse.ArgumentParser();parser.add_argument("--fixtures-only",action="store_true");args=parser.parse_args()
    if args.fixtures_only:print(fixtures(),ROOT)
    else:run()
