"""Native A/B source-audio energy-rhythm pilot. Only original nonmusical
technical fixtures, no remote model, no manual timeline edits.

Run with EG_TEST_BINARY=/path/to/v26 and EG_CHROMIUM=/path/to/chrome and
optionally EG_TEST_PORT. Existing native barcode/preview/audio QA is reused.
"""
import hashlib,json,os,pathlib,re,shutil,subprocess,time
import numpy as np
from playwright.sync_api import sync_playwright
import reference_edit_browser as fixture

fixture.PORT=int(os.environ.get("EG_TEST_PORT","17996"))
fixture.BASE=f"http://127.0.0.1:{fixture.PORT}"
ROOT=fixture.ROOT; RATE=fixture.RATE; FPS=fixture.FPS
ALIGNED=ROOT/"aligned-pulse-reference.mp4"
SHIFTED=ROOT/"phase-shifted-reference.mp4"
RAW=fixture.RAW_PATH
RAW_PERIOD=.7
RAW_PHASE=.173
EVIDENCE=pathlib.Path(os.environ["EG_RHYTHM_CANONICAL_EVIDENCE"]) if os.environ.get("EG_RHYTHM_CANONICAL_EVIDENCE") else None

def mux_pulses(video,path,seconds,period,phase,freq,base_chirp=False):
    # Independent rectangular calibration energy pulses, no melody/meter.
    # Small sustained raw chirp gives unique source time even between pulses.
    t=np.arange(seconds*RATE,dtype=np.float64)/RATE
    env=(np.mod(t-phase,period)<.045).astype(np.float64)
    signal=.52*np.sin(2*np.pi*freq*t)*env
    if base_chirp:
        signal+=.06*np.sin(2*np.pi*(205*t+1.85*t*t))+.012*np.sin(2*np.pi*410*t)
    wav=path.with_suffix(".wav")
    fixture.write_wav(wav,signal)
    fixture.ff("-y","-i",video,"-i",wav,"-map","0:v:0","-map","1:a:0","-c:v","copy",
               "-c:a","aac","-b:a","192k","-t",seconds,path)
    wav.unlink()

def make_fixtures():
    if EVIDENCE:
        # Test-only reuse of the exact previous fully decoded A/B originals
        # and canonical output. Verify recorded bytes before importing.
        manifest={name:digest for digest,name in (line.strip().split(maxsplit=1) for line in (EVIDENCE/"manifest.sha256").read_text().splitlines() if line.strip())}
        for name in ("aligned-pulse-reference.mp4","phase-shifted-reference.mp4","raw-moving-calibration.mp4","canonical.mp4","canonical-project.json","canonical-result.json"):
            assert hashlib.sha256((EVIDENCE/name).read_bytes()).hexdigest()==manifest[name],name
        for p in (ALIGNED,SHIFTED,RAW):shutil.copyfile(EVIDENCE/p.name,p)
        return {p:hashlib.sha256(p.read_bytes()).hexdigest() for p in (ALIGNED,SHIFTED,RAW)}
    same=ROOT/"reference-identical-video.mp4"
    fixture.make_video(same,6,False,1.,870)
    mux_pulses(same,ALIGNED,6,.5,0.,870)
    mux_pulses(same,SHIFTED,6,.5,.25,870)
    video=ROOT/"raw-original-moving-barcode.mp4"
    fixture.make_video(video,fixture.RAWSEC,False)
    mux_pulses(video,RAW,fixture.RAWSEC,RAW_PERIOD,RAW_PHASE,350,True)
    # Bit-identical decoded visuals in the A/B reference; only audio phase.
    def visual_hash(p):
        return hashlib.sha256(fixture.ff("-i",p,"-an","-pix_fmt","rgb24","-f","rawvideo","pipe:1")).hexdigest()
    assert visual_hash(ALIGNED)==visual_hash(SHIFTED)
    return {p:hashlib.sha256(p.read_bytes()).hexdigest() for p in (ALIGNED,SHIFTED,RAW)}

def independent_onset_matches(project,movie):
    """Use the independently generated raw phase, not app-reported matches.
    Also require actual decoded PCM energy around the predicted pulse."""
    samples=fixture.decode_audio(movie)
    media=fixture.tr(project,"Media")
    raw_pulses=np.arange(RAW_PHASE,fixture.RAWSEC,RAW_PERIOD)
    matched=0; distances=[]; measured=[]
    for clip in media[1:]:
        t=clip["source_in"]
        # Actual known pulse generator can disagree with a coarse detector by
        # up to one 20 ms analysis hop; keep the independent 100 ms window.
        valid=raw_pulses[(raw_pulses>=t-.020)&(raw_pulses<=t+.100)]
        dt=float(valid[0]-t) if len(valid) else None
        distances.append(dt)
        if dt is None:continue
        # Pulse may begin a few ms before cut; actual post-cut energy must
        # still be present outside the click fade. Measure a 15ms PCM window.
        begin=clip["start"]+max(.020,dt+.008)
        end=begin+.015
        lo=round(begin*RATE);hi=round(end*RATE)
        rms=float(np.sqrt(np.mean(samples[lo:hi]**2)))
        measured.append(rms)
        if rms>.10:matched+=1
    return dict(independent_matches=matched,independent_distances_seconds=distances,
                measured_pulse_rms=measured,cut_count=len(media)-1)

def dark_fraction(project):
    # Fixture's raw source dims during first 0.5 s of each 2.5 s. Count the
    # independent selected raw frames, not the optimizer's salience score.
    frames=np.concatenate([np.arange(fixture.frame(c["source_in"]),fixture.frame(c["source_in"]+c["duration"]))
                          for c in fixture.tr(project,"Media")])
    return float(np.mean((frames%(FPS*2.5))<FPS*.5))

def profile_gate(profile,aligned):
    assert profile["cadence"]["cut_candidates"]>=4
    tr=profile["transitions"]
    assert tr["confidence"]>=.45 and tr["abrupt_candidates"]==profile["cadence"]["cut_candidates"]
    assert tr["fade_dip_candidates"]==tr["dissolve_candidates"]==0
    assert profile["audio"]["regularity"]>=.55
    if aligned:
        r=profile["rhythm"]
        assert set(r)=={"cut_count","matched_cuts","chance_fraction","confidence"}
        assert r["matched_cuts"]/r["cut_count"]>=.75 and r["confidence"]>=.35
    else:assert "rhythm" not in profile
    assert not any(x in json.dumps(profile).lower() for x in ("timestamp","waveform","onset_times","source_in","/media/"))

def run():
    hashes=make_fixtures()
    env=dict(os.environ,EG_DATA=str(fixture.DATA),EG_PORT=str(fixture.PORT),EG_OPEN_BROWSER="0")
    for k in list(env):
        if k.startswith("EG_ACTION_") or k in {"EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_ELEVENLABS_API_KEY","EG_ALLOW_MCP"}:
            env.pop(k,None)
    log=(ROOT/"native-rhythm-ab.log").open("w")
    app=subprocess.Popen([fixture.BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
    try:
        for _ in range(150):
            try:fixture.TOKEN=fixture.req("/api/session",context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("native app unavailable")
        with sync_playwright() as pw:
            opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts)
            page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(fixture.BASE+"/") else None)
            page.goto(fixture.BASE);page.locator("#import").set_input_files([str(ALIGNED),str(SHIFTED),str(RAW)])
            for _ in range(200):
                page.wait_for_timeout(200);p=fixture.state()["project"]
                if len(p["assets"])==3:break
            else:raise AssertionError("native import timeout")
            assets={a["name"]:a for a in p["assets"]};raw=assets[RAW.name]
            page.locator("#duration").select_option("15")
            page.locator("#brief").fill("Original synthetic reference rhythm test")
            page.locator("#localDesign").select_option("reference_edit")
            results={}
            for path,aligned,preserve,label in [(SHIFTED,False,True,"canonical"),(ALIGNED,True,True,"rhythm"),(ALIGNED,True,False,"muted")]:
                ref=assets[path.name]
                page.locator("#referenceAsset").select_option(ref["id"]);page.locator("#referenceRaw").select_option(raw["id"])
                if preserve:page.locator("#referencePreserveAudio").check()
                else:page.locator("#referencePreserveAudio").uncheck()
                page.locator("#referenceAuthorized").uncheck()
                assert page.locator("#referenceAnalyze").is_disabled() and page.locator("#run").is_disabled()
                page.locator("#referenceAuthorized").check();before=fixture.state()
                with page.expect_response("**/api/reference/analyze",timeout=120000) as analyzed:page.locator("#referenceAnalyze").click()
                ar=analyzed.value;assert ar.ok,(ar.status,ar.text())
                profile=ar.json()["profile"];profile_gate(profile,aligned)
                assert fixture.state()["project"]==before["project"]
                page.wait_for_selector("#referenceProfile:visible")
                before=fixture.state()
                with page.expect_request("**/api/generate") as sent:page.locator("#run").click()
                body=sent.value.post_data_json
                assert body["reference_asset_id"]==ref["id"] and body["footage_asset_id"]==raw["id"]
                assert body["reference_authorized"] and body["preserve_original_audio"]==preserve
                p,events=fixture.wait_job(page,before)
                metrics=fixture.check_project(p,raw,ref,profile,preserve)
                assert not any(metrics["overlap_frames"])
                assert all(c.get("asset_id") not in (assets[ALIGNED.name]["id"],assets[SHIFTED.name]["id"]) for c in p["clips"])
                media=fixture.tr(p,"Media")
                metrics.update(profile=profile,dark_fraction=dark_fraction(p),source_intervals=[(fixture.frame(x["source_in"]),fixture.frame(x["duration"])) for x in media])
                event=[e["message"] for e in events if "Raw audio onset proximity:" in e["message"]]
                if aligned and preserve:
                    assert len(event)==1 and "bounded adjustment adopted" in event[0],events
                    m=re.search(r"(\d+) to (\d+) of (\d+) incoming cuts",event[0]);assert m
                    before_n,after_n,total=map(int,m.groups());assert 0<=before_n<after_n<=total==len(media)-1
                    metrics.update(app_baseline_matches=before_n,app_selected_matches=after_n)
                else:assert not event,event
                if preserve:
                    if label=="canonical" and EVIDENCE:
                        # New native canonical generation still must match
                        # the previous exact decoded output's frame intervals,
                        # grade, cadence and geometry. Reverify decoded audio
                        # against this run's newly extracted raw audio.
                        old=json.loads((EVIDENCE/"canonical-result.json").read_text())
                        assert metrics["source_intervals"]==[tuple(v) for v in old["source_intervals"]]
                        assert metrics["profile"]==old["profile"]
                        assert metrics["relative_grade"]==old["relative_grade"] and p["duration"]==15.
                        assert old["decoded_frames"]==450 and len(old["preview_barcode_checks"])==len(media)
                        movie=EVIDENCE/"canonical.mp4"
                        metrics.update(decoded_frames=old["decoded_frames"],preview_barcode_checks=old["preview_barcode_checks"],
                                       audio=fixture.verify_audio(movie,p),dissolve_pixel_checks=[],canonical_reused_sha256=hashlib.sha256(movie.read_bytes()).hexdigest())
                    else:
                        fixture.export_and_check(page,p,metrics,label)
                        movie=fixture.DATA/page.locator("#resultLink").get_attribute("href").lstrip("/")
                    metrics.update(independent_onset_matches(p,movie))
                results[label]=metrics
                print(label,metrics,flush=True)
            canonical,rhythm,muted=(results[k] for k in ("canonical","rhythm","muted"))
            assert canonical["source_intervals"]==muted["source_intervals"],"Muting raw must preserve canonical plan"
            assert canonical["profile"]["cadence"]==rhythm["profile"]["cadence"],"Reference visuals must be identical"
            assert canonical["cut_count"]==rhythm["cut_count"]
            assert rhythm["independent_matches"]>canonical["independent_matches"],(canonical,rhythm)
            assert rhythm["dark_fraction"]<=canonical["dark_fraction"]+.05,(canonical,rhythm)
            assert not errors and not outside,(errors,outside)
            (ROOT/"reference-rhythm-summary.json").write_text(json.dumps(results,indent=2))
            browser.close()
            print("PASS native independently phased rhythm A/B, decoded actual raw visual/audio cuts, mute fallback",ROOT,flush=True)
    finally:
        app.terminate()
        try:app.wait(10)
        except subprocess.TimeoutExpired:app.kill();app.wait()
        log.close()
    assert all(hashlib.sha256(path.read_bytes()).hexdigest()==digest for path,digest in hashes.items())

if __name__=="__main__":run()
