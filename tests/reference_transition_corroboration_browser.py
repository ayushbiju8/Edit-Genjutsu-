"""Native A/B: four-shot moving-dissolve cadence corroboration regression.

Both similarly paced landscape references use the same original synthetic moving
test pattern family and independent nonmusical calibration tones. A has
four hard-cut shots, B four moving shots with three genuine crossfades.
The four-shot moving fixture matches the native Rust regression, with a
separate nonmusical calibration channel. The analyzer should
estimate comparable cadence and different transition character. The same
32-second raw barcode/chirp source is automatically edited to 15 seconds.
Verify real native timeline, real preview and decoded pixels/audio; no
manual timeline commands, external requests, protected media or model.
"""
import hashlib,json,os,subprocess,time
from playwright.sync_api import sync_playwright
import reference_edit_browser as fixture

# Reuse the independently checked source barcode and chirp fixture, native
# API and export/decode helpers. Isolate test paths/environment.
fixture.PORT=int(os.environ.get("EG_TEST_PORT","17988"))
fixture.BASE=f"http://127.0.0.1:{fixture.PORT}"
ROOT=fixture.ROOT
HARD_PATH=ROOT/"slow-abrupt-reference-original.mp4"
GRADUAL_PATH=ROOT/"slow-moving-dissolve-reference-original.mp4"
FPS=fixture.FPS
OUTSEC=fixture.OUTSEC

def make_reference(path,gradual,tone):
    duration="4" if gradual else "3.333333333"
    args=["ffmpeg","-v","error","-nostdin","-y"]
    shots=4
    length="13" if gradual else "13.333333333"
    for _ in range(shots):
        args+=["-f","lavfi","-i",f"testsrc2=size=192x108:rate=24:duration={duration}"]
    args+=["-f","lavfi","-i",f"sine=frequency={tone}:sample_rate=48000:duration={length}"]
    intro="[0:v]hue=h=0:s=1,setsar=1[a];[1:v]hue=h=120:s=1,hflip,setsar=1[b];[2:v]hue=h=240:s=1,vflip,setsar=1[c];"
    intro+="[3:v]hue=h=60:s=1,hflip,vflip,setsar=1[d];"
    if gradual:
        path_filters="[a][b]xfade=transition=fade:duration=1:offset=3[ab];[ab][c]xfade=transition=fade:duration=1:offset=6[abc];[abc][d]xfade=transition=fade:duration=1:offset=9[v]"
    else:
        path_filters="[a][b][c][d]concat=n=4:v=1:a=0[v]"
    args+=["-filter_complex_threads","1","-filter_complex",intro+path_filters,"-map","[v]","-map",f"{shots}:a:0",
           "-c:v","libx264","-pix_fmt","yuv420p","-threads","1","-c:a","aac","-b:a","128k","-t",length,str(path)]
    subprocess.run(args,check=True,timeout=30)
    return hashlib.sha256(path.read_bytes()).hexdigest()

def verify_character(profile,gradual):
    assert profile["landscape"] and abs(profile["display_aspect"]-16/9)<.03,profile
    c=profile["cadence"];t=profile.get("transitions")
    assert t and t["confidence"]>=.45,(c,t)
    assert c["cut_candidates"]==3 and 2.9<=c["median_shot_seconds"]<=3.7 and c["confidence"]>=.45,(c,t)
    if gradual:
        assert abs(c["median_shot_seconds"]-3.25)<.30,c
        assert (t["abrupt_candidates"],t["fade_dip_candidates"],t["dissolve_candidates"])==(0,0,3),t
        assert t["fractions"]==[0.,0.,1.],t
    else:
        assert (t["abrupt_candidates"],t["fade_dip_candidates"],t["dissolve_candidates"])==(3,0,0),t
        assert t["fractions"]==[1.,0.,0.],t
    assert not any(key in json.dumps(profile).lower() for key in (".mp4","/media/","timestamps","boundaries","source_in","reference_asset_id","raw_asset_id"))
    assert profile["raw_look"] and profile["sample_count"]>=76
    return c,t

def check_native_project(p,raw,reference,profile,gradual):
    # Both references are intentionally landscape, so v21's core helper
    # uses the landscape path (neither file is its FAST_PATH).
    result=fixture.check_project(p,raw,reference,profile,True)
    media=fixture.tr(p,"Media");voices=fixture.tr(p,"Voice");scenes=fixture.tr(p,"Scenes")
    assert len(media)==len(voices)==len(scenes)>1
    assert all(c.get("asset_id")!=reference["id"] for c in p["clips"])
    overlaps=result["overlap_frames"]
    if gradual:
        assert any(o>=3 for o in overlaps),("real gradual reference produced no dissolve handles",result)
        for i,o in enumerate(overlaps):
            if o:
                assert i>0 and fixture.frame(voices[i]["fade_in"])==o and fixture.frame(voices[i-1]["fade_out"])==o
    else:
        assert not any(overlaps),("slow abrupt reference must remain direct cuts despite cadence",result)
        # Native non-overlapping de-click fades (18/25 ms) are intentional.
        # They are shorter than one video frame, not an audio crossfade.
        assert all(0<=v.get("fade_in",0)<=1/FPS and 0<=v.get("fade_out",0)<=1/FPS for v in voices)
    return result

def run():
    hashes={fixture.RAW_PATH:fixture.make_video(fixture.RAW_PATH,fixture.RAWSEC,False),
            HARD_PATH:make_reference(HARD_PATH,False,870),
            GRADUAL_PATH:make_reference(GRADUAL_PATH,True,1140)}
    env=dict(os.environ,EG_DATA=str(fixture.DATA),EG_PORT=str(fixture.PORT),EG_OPEN_BROWSER="0")
    for k in list(env):
        if k.startswith("EG_ACTION_") or k in {"EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_ELEVENLABS_API_KEY","EG_ALLOW_MCP"}:
            env.pop(k,None)
    log=(ROOT/"native-transition-corroboration.log").open("w")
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
            page.route("**/*",lambda r:r.continue_() if r.request.url.startswith(fixture.BASE+"/") else r.abort())
            page.goto(fixture.BASE)
            page.locator("#import").set_input_files([str(HARD_PATH),str(GRADUAL_PATH),str(fixture.RAW_PATH)])
            for _ in range(200):
                page.wait_for_timeout(200);p=fixture.state()["project"]
                if len(p["assets"])==3:break
            else:raise AssertionError("native import timeout")
            assets={a["name"]:a for a in p["assets"]};raw=assets[fixture.RAW_PATH.name]
            page.locator("#duration").select_option("15")
            page.locator("#brief").fill("Original synthetic reference-style comparison")
            page.locator("#localDesign").select_option("reference_edit")
            results=[]
            for file,gradual,label in ((HARD_PATH,False,"slow-abrupt"),(GRADUAL_PATH,True,"slow-moving-dissolve")):
                reference=assets[file.name]
                page.locator("#referenceAsset").select_option(reference["id"])
                page.locator("#referenceRaw").select_option(raw["id"])
                page.locator("#referencePreserveAudio").check()
                page.locator("#referenceAuthorized").uncheck()
                assert page.locator("#referenceAnalyze").is_disabled() and page.locator("#run").is_disabled()
                page.locator("#referenceAuthorized").check();before=fixture.state()
                with page.expect_response("**/api/reference/analyze",timeout=120000) as analyzed:
                    page.locator("#referenceAnalyze").click()
                ar=analyzed.value;assert ar.ok,(ar.status,ar.text())
                profile=ar.json()["profile"];cadence,character=verify_character(profile,gradual)
                assert ar.request.post_data_json==dict(reference_asset_id=reference["id"],footage_asset_id=raw["id"],reference_authorized=True,project_id=before["project_id"],revision=before["revision"])
                page.wait_for_selector("#referenceProfile:visible")
                assert fixture.state()["project"]==before["project"]
                page.screenshot(path=str(ROOT/(label+"-profile.png")))
                before=fixture.state()
                with page.expect_request("**/api/generate") as sent:page.locator("#run").click()
                body=sent.value.post_data_json
                assert body["reference_asset_id"]==reference["id"] and body["footage_asset_id"]==raw["id"]
                assert body["reference_authorized"] and body["preserve_original_audio"]
                assert not body.get("visual_asset_ids") and not body.get("audio_roles") and not body.get("share_asset_labels")
                p,events=fixture.wait_job(page,before)
                metrics=check_native_project(p,raw,reference,profile,gradual)
                metrics.update(character=character,cadence=cadence,raw_asset_id=raw["id"])
                print(label,"profile",character,"cadence",cadence,"timeline",metrics,flush=True)
                fixture.export_and_check(page,p,metrics,label)
                if gradual:
                    assert metrics["dissolve_pixel_checks"],"Decoded midpoint must contain mixed real raw-source barcode bits"
                else:
                    assert not metrics["dissolve_pixel_checks"]
                results.append(metrics)
            a,b=results
            assert abs(a["cadence"]["median_shot_seconds"]-b["cadence"]["median_shot_seconds"])<=.6,(a,b)
            assert a["raw_asset_id"]==b["raw_asset_id"]
            assert not any(a["overlap_frames"]) and any(b["overlap_frames"])
            assert not errors and not outside,(errors,outside)
            (ROOT/"reference-transition-corroboration-summary.json").write_text(json.dumps(dict(abrupt=a,gradual=b),indent=2))
            browser.close()
            print("PASS native hard vs genuine moving dissolve at comparable cadence: raw-only real visual/audio cuts, decoded frames and mix",ROOT,flush=True)
    finally:
        app.terminate()
        try:app.wait(10)
        except subprocess.TimeoutExpired:app.kill();app.wait()
        log.close()
    assert all(hashlib.sha256(path.read_bytes()).hexdigest()==digest for path,digest in hashes.items())

if __name__=="__main__":run()
