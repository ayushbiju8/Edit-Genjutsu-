"""Native v27 mixed-reference transition acceptance, original synthetic media.

Two 18s moving technical references with nearly equal cadence. A: five hard
cuts shots; B: five shots grouped into hard separation + two one-second
moving dissolves (unordered 2 abrupt, 2 gradual). Edit the same 32s raw
barcode/chirp source for both. Never store/replay reference timestamps.
Run only when the render host is free: two strict 720p 15-second exports.
"""
import hashlib,json,os,subprocess,time
import numpy as np
from playwright.sync_api import sync_playwright
import reference_edit_browser as fixture
from highlights_transition_browser import ease

fixture.PORT=int(os.environ.get("EG_TEST_PORT","17975"))
fixture.BASE=f"http://127.0.0.1:{fixture.PORT}"
ROOT=fixture.ROOT;FPS=fixture.FPS
HARD=ROOT/"mixed-qa-all-hard.mp4";MIXED=ROOT/"mixed-qa-two-dissolves.mp4"

def make_reference(path,mixed,tone):
    args=["ffmpeg","-v","error","-nostdin","-y"]
    for _ in range(5):
        args+=["-f","lavfi","-i",f"testsrc2=size=192x108:rate=24:duration={'4' if mixed else '3.6'}"]
    args+=["-f","lavfi","-i",f"sine=frequency={tone}:sample_rate=48000:duration=18"]
    intro="[0:v]hue=h=0:s=1,setsar=1[a];[1:v]hue=h=120:s=1,hflip,setsar=1[b];[2:v]hue=h=240:s=1,vflip,setsar=1[c];[3:v]hue=h=60:s=1,hflip,vflip,setsar=1[d];[4:v]hue=h=180:s=1,setsar=1[e];"
    if mixed:
        # A | B~C | D~E. Only the unordered aggregate is available to edit.
        transition="[b][c]xfade=transition=fade:duration=1:offset=3[bc];[d][e]xfade=transition=fade:duration=1:offset=3[de];[a][bc][de]concat=n=3:v=1:a=0[v]"
    else:transition="[a][b][c][d][e]concat=n=5:v=1:a=0[v]"
    args+=["-filter_complex_threads","1","-filter_complex",intro+transition,"-map","[v]","-map","5:a:0",
           "-c:v","libx264","-pix_fmt","yuv420p","-threads","1","-c:a","aac","-b:a","128k","-t","18",str(path)]
    subprocess.run(args,check=True,timeout=45);return hashlib.sha256(path.read_bytes()).hexdigest()

def check_profile(profile,mixed):
    c=profile["cadence"];t=profile["transitions"]
    assert profile["landscape"] and t["confidence"]>=.60
    assert c["cut_candidates"]==4 and 3.1<=c["median_shot_seconds"]<=4.2,(c,t)
    assert (t["abrupt_candidates"],t["fade_dip_candidates"],t["dissolve_candidates"])==((2,0,2) if mixed else (4,0,0)),t
    assert t["fractions"]==([.5,0.,.5] if mixed else [1.,0.,0.])
    assert not profile.get("rhythm"),profile
    assert not any(k in json.dumps(profile).lower() for k in ("/media/","timestamps","boundaries","source_in","reference_asset_id","raw_asset_id"))
    return c["median_shot_seconds"]

def cores(p):
    result=[]
    for s,c in zip(fixture.tr(p,"Scenes"),fixture.tr(p,"Media")):
        h=fixture.frame(s["start"]-c["start"])
        result.append((fixture.frame(s["start"]),fixture.frame(s["duration"]),fixture.frame(c["source_in"])+h,c["asset_id"]))
    return result

def verify_quota(p,metrics):
    overlaps=metrics["overlap_frames"]
    n=len(overlaps)-1
    # Compute feasible handle eligibility independently from selected cores;
    # source footage is the only timing input to placement.
    core=cores(p);eligible=[]
    for a,b in zip(core,core[1:]):
        gap=b[2]-a[2]-a[1]
        eligible.append(min(round(.42*FPS),gap,a[1]//4,b[1]//4))
    target=int(np.floor(n*.5+.5));expected=min(target,sum(h>=3 for h in eligible))
    assert sum(h>0 for h in overlaps)==expected,(expected,overlaps,eligible)
    assert expected>0 and expected<n,(expected,n)
    for h,limit in zip(overlaps[1:],eligible):
        assert h==0 or h==limit
    return dict(boundaries=n,target=target,actual=expected,eligible=eligible)

def grade_source(src,media):
    # Approximate the actual ordered native CSS brightness/contrast/
    # saturation filters independently, with clamping at the output.
    e=media["effects"];x=src.astype(np.float32)*e["brightness"]
    x=(x-127.5)*e["contrast"]+127.5
    lum=np.sum(x*np.array([.213,.715,.072],np.float32),axis=2,keepdims=True)
    return np.clip(lum+(x-lum)*e["saturation"],0,255)

def all_decoded_checks(path,p):
    size=(320,180);w,h=size
    decode=lambda file:np.frombuffer(fixture.ff("-i",file,"-an","-vf",f"scale={w}:{h}:flags=area","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1"),np.uint8).reshape(-1,h,w,3)
    raw=decode(fixture.RAW_PATH);out=decode(path);media=fixture.tr(p,"Media")
    assert len(out)==450
    assert all(not any(k["property"]=="scale" for k in c.get("keyframes",[])) for c in media), "fixture unexpectedly enables scale; independent prediction requires neutral source geometry"
    comparisons=[];core_frames=0;blended=0
    for k,img in enumerate(out):
        active=[c for c in media if fixture.frame(c["start"])<=k<fixture.frame(c["start"]+c["duration"])]
        assert len(active) in (1,2)
        if len(active)==1:
            c=active[0];source=fixture.frame(c["source_in"])+k-fixture.frame(c["start"])
            assert abs(fixture.barcode(img,False)-source)<=1,(k,source)
            core_frames+=1
        else:
            a,b=active;start=fixture.frame(b["start"]);end=fixture.frame(a["start"]+a["duration"])
            if k==start or k>=end-1:continue
            blended+=1
            aa=fixture.frame(a["source_in"])+k-fixture.frame(a["start"])
            bb=fixture.frame(b["source_in"])+k-start
            alpha=ease((k-start)/(end-start),b["keyframes"][0]["curve"])
            actual=img.astype(np.float32)
            roi=(slice(12,169),slice(12,308))
            graded=lambda c,i:grade_source(raw[i],c)[roi]
            mae=lambda pred:float(np.abs(actual[roi]-pred).mean())
            mix=(1-alpha)*graded(a,aa)+alpha*graded(b,bb)
            # Two held-source endpoint hypotheses (the more favorable of the
            # start/end endpoints) must lose to moving real source frames.
            held_a=min(mae((1-alpha)*graded(a,aa+j-k)+alpha*graded(b,bb)) for j in (start,end-1))
            held_b=min(mae((1-alpha)*graded(a,aa)+alpha*graded(b,bb+j-k)) for j in (start,end-1))
            comparisons.append((mae(mix),held_a,held_b))
    if comparisons:
        m,o,i=np.mean(comparisons,axis=0)
        assert m<5 and m<o and m<i,(m,o,i,comparisons)
        return dict(core_frames=core_frames,interior_blend_frames=blended,moving_mae=float(m),held_outgoing_mae=float(o),held_incoming_mae=float(i))
    return dict(core_frames=core_frames,interior_blend_frames=0)

def run():
    hashes={fixture.RAW_PATH:fixture.make_video(fixture.RAW_PATH,fixture.RAWSEC,False),
            HARD:make_reference(HARD,False,870),MIXED:make_reference(MIXED,True,1140)}
    env=dict(os.environ,EG_DATA=str(fixture.DATA),EG_PORT=str(fixture.PORT),EG_OPEN_BROWSER="0")
    for k in list(env):
        if k.startswith("EG_ACTION_") or k in {"EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_ELEVENLABS_API_KEY","EG_ALLOW_MCP"}:env.pop(k,None)
    log=(ROOT/"native-mixed.log").open("w");app=subprocess.Popen([fixture.BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
    try:
        for _ in range(150):
            try:fixture.TOKEN=fixture.req("/api/session",context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("native app unavailable")
        with sync_playwright() as pw:
            opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            outside=[];errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            def route(r):
                if r.request.url.startswith(fixture.BASE+"/"):r.continue_()
                else:outside.append(r.request.url);r.abort()
            page.route("**/*",route);page.goto(fixture.BASE)
            page.locator("#import").set_input_files([str(HARD),str(MIXED),str(fixture.RAW_PATH)])
            for _ in range(200):
                page.wait_for_timeout(200);p=fixture.state()["project"]
                if len(p["assets"])==3:break
            else:raise AssertionError("native import timeout")
            assets={a["name"]:a for a in p["assets"]};raw=assets[fixture.RAW_PATH.name]
            page.locator("#duration").select_option("15");page.locator("#brief").fill("Original synthetic reference style")
            page.locator("#localDesign").select_option("reference_edit")
            results=[]
            def generate():
                before=fixture.state()
                page.locator("#run").click()
                return fixture.wait_job(page,before)[0]
            for path,mixed,label in ((HARD,False,"hard"),(MIXED,True,"mixed")):
                ref=assets[path.name];page.locator("#referenceAsset").select_option(ref["id"]);page.locator("#referenceRaw").select_option(raw["id"])
                page.locator("#referencePreserveAudio").check();page.locator("#referenceAuthorized").uncheck()
                assert page.locator("#referenceAnalyze").is_disabled() and page.locator("#run").is_disabled()
                page.locator("#referenceAuthorized").check();before=fixture.state()
                with page.expect_response("**/api/reference/analyze",timeout=120000) as analyzed:page.locator("#referenceAnalyze").click()
                assert analyzed.value.ok,analyzed.value.text();profile=analyzed.value.json()["profile"]
                median=check_profile(profile,mixed);assert fixture.state()["project"]==before["project"]
                p=generate();metrics=fixture.check_project(p,raw,ref,profile,True);metrics["median"]=median
                if mixed:metrics["quota"]=verify_quota(p,metrics)
                else:assert not any(metrics["overlap_frames"])
                fixture.export_and_check(page,p,metrics,label)
                video=__import__("pathlib").Path((ROOT/(label+"-export-path.txt")).read_text())
                metrics["independent"]=all_decoded_checks(video,p)
                assert metrics["audio"]["correlation"]>.99,metrics["audio"]
                (ROOT/(label+"-complete-result.json")).write_text(json.dumps(metrics,indent=2))
                results.append((p,metrics))
            assert abs(results[0][1]["median"]-results[1][1]["median"])<.6
            # Same reviewed mixed reference with explicit user override:
            # same cores, no moving overlap or raw rhythm refinement.
            page.locator("#brief").fill("Original synthetic reference style, hard cuts")
            if not page.locator("#referenceAuthorized").is_checked():page.locator("#referenceAuthorized").check()
            mixed_project=results[1][0];hard_override=generate()
            assert cores(mixed_project)==cores(hard_override)
            assert not any(k["property"]=="opacity" for c in fixture.tr(hard_override,"Media") for k in c.get("keyframes",[]))
            signature=lambda q:{k:v for k,v in q.items() if k!="revision"}
            rev=fixture.state()["revision"];page.locator("#undo").click()
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=rev+1)
            assert signature(fixture.state()["project"])==signature(mixed_project)
            rev=fixture.state()["revision"];page.locator("#redo").click()
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=rev+1)
            assert signature(fixture.state()["project"])==signature(hard_override)
            assert not outside and not errors,(outside,errors);browser.close()
            print("PASS native mixed reference A/B and hard override",json.dumps([r[1] for r in results]),ROOT,flush=True)
    finally:app.terminate();app.wait(10);log.close()
    assert all(hashlib.sha256(path.read_bytes()).hexdigest()==digest for path,digest in hashes.items())
if __name__=="__main__":run()
