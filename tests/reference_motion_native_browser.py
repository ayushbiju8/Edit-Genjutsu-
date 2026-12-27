"""Original same-lag motion fixture and native no-motion A/B timeline QA.

Run --fixtures-only to create the source videos/manifest without browser work.
Default uses actual native import/analyze/generate, not a manual timeline.
Preview and optional --export verify original raw frame fingerprint, full source corners, contained scale and PCM.
"""
import argparse,base64,hashlib,http.server,io,json,os,pathlib,shutil,subprocess,threading,time
import numpy as np
from PIL import Image
from playwright.sync_api import sync_playwright
import reference_edit_browser as fixture
fixture.PORT=int(os.environ.get("EG_TEST_PORT","17998"))
fixture.BASE=f"http://127.0.0.1:{fixture.PORT}"
ROOT=fixture.ROOT; RAW=fixture.RAW_PATH; REF=ROOT/"original-coherent-pan-reference.mp4"
SR=8; W=192; H=108; FPS=fixture.FPS
CHECK_W,CHECK_H=384,216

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
    # Test-only exact original reuse across candidates. Verify input hashes
    # before import; never use a user-media path in production.
    evidence=os.environ.get("EG_MOTION_FIXTURE_EVIDENCE")
    if evidence:
        src=pathlib.Path(evidence);old=json.loads((src/"motion-fixture-manifest.json").read_text())["hashes"]
        for p in (REF,RAW):
            assert hashlib.sha256((src/p.name).read_bytes()).hexdigest()==old[p.name]
            shutil.copyfile(src/p.name,p)
    else:make_motion_video(REF,8,True);make_motion_video(RAW,fixture.RAWSEC,False)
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


def scale_at(clip,frame):
    keys=motion_keys(clip)
    if not keys:return clip.get("scale",1.)
    local=frame-fixture.frame(clip["start"])
    if local<=keys[0]["frame"]:return keys[0]["value"]
    def cubic(b,c,t):return 3*(1-t)**2*t*b+3*(1-t)*t*t*c+t*t*t
    for k,j in zip(keys,keys[1:]):
        if local<=j["frame"]:
            x=(local-k["frame"])/(j["frame"]-k["frame"]);lo,hi=0.,1.
            curve=k["curve"]
            for _ in range(32):
                mid=(lo+hi)/2
                if cubic(curve[0],curve[2],mid)<x:lo=mid
                else:hi=mid
            return k["value"]+(j["value"]-k["value"])*cubic(curve[1],curve[3],(lo+hi)/2)
    return keys[-1]["value"]

def normalized_corr(a,b):
    a=np.asarray(a,dtype=np.float64).ravel();b=np.asarray(b,dtype=np.float64).ravel()
    a=a-a.mean();b=b-b.mean()
    return float(np.dot(a,b)/(np.sqrt(np.dot(a,a)*np.dot(b,b))+1e-12))

def full_source_view(image,scale):
    # Native Clean/contain uses a centered full-bleed 16:9 geometry. Inverse
    # sample the *entire* predicted source rectangle, not just its center;
    # a cropped/shrunken/wrong transform will shift random edge textures.
    iw,ih=image.size;rw=iw*scale;rh=ih*scale
    box=((iw-rw)/2,(ih-rh)/2,(iw+rw)/2,(ih+rh)/2)
    return np.asarray(image.transform((W,H),Image.Transform.EXTENT,box,Image.Resampling.BILINEAR),dtype=np.float64).mean(axis=2)

def pixel_proof(image,clip,frame,raw_frames,strict=True):
    expected_scale=scale_at(clip,frame)
    source_t=clip["source_in"]+frame/FPS-clip["start"]
    expected_frame=min(len(raw_frames)-1,max(0,int(np.floor(source_t*SR+1e-6))))
    full=full_source_view(image,expected_scale)
    observed=sum(int(float(np.mean(full[H-8:H-4,9+bit*4:11+bit*4]))>110)<<bit for bit in range(8))
    # Fingerprint is unique over exact 256 source frames. Allow one 8fps
    # decoder hold-frame rounding, never a fabricated or reference frame.
    if abs(observed-expected_frame)>1:
        raise AssertionError(("wrong original raw fingerprint",frame,expected_frame,observed))
    reference=raw_frames[observed].astype(np.float64).mean(axis=2)
    # A slight output/downsample boundary rounding is harmless. Compare
    # four actual corner patches and full frame, allowing legal grade.
    roi=lambda a:a[2:-10,2:-2]
    corr=normalized_corr(roi(full),roi(reference))
    corners=[normalized_corr(full[y:y+12,x:x+12],reference[y:y+12,x:x+12])
             for x,y in ((2,2),(W-14,2),(2,H-25),(W-14,H-25))]
    # Independent best-fit inverse scale from original pixels (no use of
    # renderer internals); only exact source texture can correlate strongly.
    candidates=np.arange(.92,1.001,.005)
    scored=[(normalized_corr(roi(full_source_view(image,float(s))),roi(reference)),float(s)) for s in candidates]
    score,measured=max(scored)
    assert corr>.88 and min(corners)>.72,(frame,expected_scale,corr,corners,measured)
    assert abs(measured-expected_scale)<=.012,(frame,expected_scale,measured,score)
    return dict(frame=frame,source_expected=expected_frame,source_fingerprint=observed,
                expected_scale=expected_scale,measured_scale=measured,whole_source_corr=corr,corner_corr=corners)

def sample_points(project):
    ms=clips(project);scenes=fixture.tr(project,"Scenes")
    animated=next(i for i,c in enumerate(ms) if motion_keys(c))
    mobile=None
    for i,(c,sc) in enumerate(zip(ms,scenes)):
        start=c["source_in"]+sc["start"]-c["start"]+(sc["duration"]-1)/2
        if not motion_keys(c) and sc["duration"]>=1 and int(start//4)%2==1 and int((start+1-1e-7)//4)==int(start//4):
            mobile=i;break
    assert mobile is not None
    points=[]
    for i in (animated,mobile):
        c=ms[i];sc=scenes[i];start=fixture.frame(sc["start"]);end=fixture.frame(sc["start"]+sc["duration"])-1
        outgoing=fixture.frame(scenes[i+1]["start"]-ms[i+1]["start"]) if i+1<len(ms) else 0
        end-=outgoing
        assert end-start>=FPS//2
        # Sample the stable shot at both ends of its real non-overlap core;
        # sample the already mobile shot once. All sampled frames have one
        # active Media source, avoiding mixed-frame correlation.
        frames=[start+1,end-1] if i==animated else [(start+end)//2]
        for k in frames:
            active=[x for x in ms if fixture.frame(x["start"])<=k<fixture.frame(x["start"]+x["duration"])]
            assert len(active)==1,(k,active);points.append((k,c))
    assert scale_at(points[1][1],points[1][0])-scale_at(points[0][1],points[0][0])>=.012
    return points

def preview_and_check(page,project,raw_frames,points):
    result={};frames={}
    for k,c in points:
        page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",k/FPS)
        last=None
        for _ in range(20):
            page.wait_for_timeout(300)
            png=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",",1)[1])
            image=Image.open(io.BytesIO(png)).convert("RGB").resize((CHECK_W,CHECK_H),Image.Resampling.LANCZOS)
            try:proof=pixel_proof(image,c,k,raw_frames);break
            except AssertionError as exc:last=exc
        else:
            image.save(ROOT/f"preview-motion-unsettled-{k}.png")
            raise AssertionError(("native preview not settled/source framing mismatch",k,last))
        image.save(ROOT/f"motion-preview-{k}.png")
        result[str(k)]=proof;frames[k]=np.asarray(image,dtype=np.int16)
    print("actual native preview pixel proof",result,flush=True)
    return result,frames

def strict_export(page,project,raw_frames,points,previews):
    previous=page.locator("#resultLink").get_attribute("href") or ""
    http={"last_successful_frame":None,"frame_responses":0,"errors":[],"failed_requests":[],"terminal_responses":[]}
    def response(r):
        if "/api/export" not in r.url:return
        path=r.url.split(fixture.BASE,1)[-1]
        if "/frame/" in path:
            http["frame_responses"]+=1
            if r.ok:
                http["last_successful_frame"]=int(path.rsplit("/",1)[-1])
                return
        if not r.ok:
            try:body=r.text()[:500]
            except Exception:body="unavailable"
            http["errors"].append(dict(path=path,status=r.status,body=body))
        elif "/frame/" not in path:http["terminal_responses"].append(dict(path=path,status=r.status))
    def requestfailed(r):
        if "/api/export" in r.url:http["failed_requests"].append(dict(path=r.url.split(fixture.BASE,1)[-1],failure=r.failure))
    page.on("response",response);page.on("requestfailed",requestfailed)
    page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
    try:
        terminal=fixture.wait_strict_terminal(page,previous)
    except Exception as exc:
        terminal=dict(ok=False,message="wait error: "+str(exc),progress=page.locator("#exportProgress").text_content())
    http["terminal"]=terminal;http["worker_events"]=[dict(phase=e["phase"],worker=e["worker"],message=e["message"]) for e in fixture.state()["events"][-15:]]
    (ROOT/"export-http-proof.json").write_text(json.dumps(http,indent=2))
    print("native strict export terminal / frame HTTP diagnostics",http,flush=True)
    if not terminal["ok"]:
        page.screenshot(path=str(ROOT/"motion-export-error.png"))
        raise AssertionError(("Strict native export stopped before publishing",terminal["message"],http))
    movie=fixture.DATA/terminal["href"].lstrip("/")
    fixture.ff("-i",movie,"-f","null","-")
    info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(movie)]))["streams"]
    v=next(s for s in info if s["codec_type"]=="video")
    expected_frames=fixture.OUTSEC*FPS
    assert (v["width"],v["height"],int(v["nb_frames"]))==(1280,720,expected_frames),info
    assert any(s["codec_type"]=="audio" for s in info)
    pixels=fixture.ff("-i",movie,"-an","-vf",f"scale={CHECK_W}:{CHECK_H}:flags=area","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1")
    decoded=np.frombuffer(pixels,np.uint8).reshape(-1,CHECK_H,CHECK_W,3);assert len(decoded)==expected_frames
    checks=[]
    for k,c in points:
        proof=pixel_proof(Image.fromarray(decoded[k]),c,k,raw_frames)
        err=float(np.mean(abs(decoded[k].astype(np.int16)-previews[k])))
        assert err<15,(k,err)
        proof.update(preview_export_mae=err);checks.append(proof)
    # Reconstruct exact raw audio intervals/fades against actual native
    # extracted WAV and decoded final AAC. This fixture uses a unique chirp;
    # the inherited frequency-band check is not used as evidence of reference
    # rejection for this fixture (source identity/correlation are).
    audio=fixture.verify_audio(movie,project)
    (ROOT/"motion-export-path.txt").write_text(str(movie))
    result=dict(decoded_frames=expected_frames,source_picture_checks=checks,audio=audio,export_sha256=hashlib.sha256(movie.read_bytes()).hexdigest())
    (ROOT/"motion-export-proof.json").write_text(json.dumps(result,indent=2))
    print("actual strict native motion export",result,flush=True)
    return result

def deny_proxy(env):
    # App backend is configured with a local deny/count proxy; localhost
    # native requests bypass it, all other proxy-aware HTTP(S) is denied.
    denied=[]
    class Deny(http.server.BaseHTTPRequestHandler):
        def blocked(self):
            denied.append((self.command,self.path));self.send_error(403,"Native local QA denies external traffic")
        do_CONNECT=do_GET=do_POST=do_HEAD=do_PUT=do_DELETE=do_OPTIONS=blocked
        def log_message(self,*args):pass
    proxy=http.server.ThreadingHTTPServer(("127.0.0.1",0),Deny)
    threading.Thread(target=proxy.serve_forever,daemon=True).start()
    address=f"http://127.0.0.1:{proxy.server_port}"
    for k in ("HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"):env[k]=address
    env["NO_PROXY"]=env["no_proxy"]="127.0.0.1,localhost"
    return proxy,denied

def run(do_export=False,longer=False):
    # The 15s run on this exact raw fixture intentionally selected only
    # already-mobile cores, correctly abstaining. Request 30s in the actual
    # UI; reference edit clips this 32s recording to its native 24s budget,
    # ensuring enough selected cores to test stable AND mobile motion.
    fixture.OUTSEC=24 if longer else 15
    hashes=fixtures()
    raw_frames=np.frombuffer(fixture.ff("-i",RAW,"-an","-pix_fmt","rgb24","-f","rawvideo","pipe:1"),np.uint8).reshape(-1,H,W,3)
    assert len(raw_frames)==fixture.RAWSEC*SR
    env=dict(os.environ,EG_DATA=str(fixture.DATA),EG_PORT=str(fixture.PORT),EG_OPEN_BROWSER="0")
    for k in list(env):
        if k.startswith("EG_ACTION_") or k in {"EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_ELEVENLABS_API_KEY","EG_ALLOW_MCP"}:
            env.pop(k,None)
    proxy,denied=deny_proxy(env)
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
            def route(r):
                u=r.request.url
                if u.startswith(("http:","https:")) and not u.startswith(fixture.BASE+"/"):
                    outside.append(u);r.abort()
                else:r.continue_()
            page.route("**/*",route)
            page.goto(fixture.BASE);page.locator("#import").set_input_files([str(REF),str(RAW)])
            for _ in range(200):
                page.wait_for_timeout(200);p=fixture.state()["project"]
                if len(p["assets"])==2:break
            else:raise AssertionError("native import timeout")
            assets={a["name"]:a for a in p["assets"]};raw=assets[RAW.name];ref=assets[REF.name]
            page.locator("#duration").select_option("30" if longer else "15");page.locator("#localDesign").select_option("reference_edit")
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
                if label=="motion":
                    metrics.update(verify_motion(p))
                    points=sample_points(p);proof,previews=preview_and_check(page,p,raw_frames,points)
                    metrics["preview_picture_checks"]=proof
                    if do_export:metrics["export"]=strict_export(page,p,raw_frames,points,previews)
                else:assert all(not motion_keys(c) for c in clips(p))
                assert all(c.get("asset_id")!=ref["id"] for c in p["clips"])
                (ROOT/(label+"-project.json")).write_text(json.dumps(p,indent=2))
                (ROOT/(label+"-metrics.json")).write_text(json.dumps(metrics,indent=2))
                page.screenshot(path=str(ROOT/(label+"-editor.png")))
                outputs.append(p);print(label,metrics,flush=True)
            assert normalized(outputs[0])==normalized(outputs[1]),"Motion opt-out changed canonical source/audio timeline"
            assert not errors and not outside and not denied,(errors,outside,denied)
            (ROOT/"network-proof.json").write_text(json.dumps(dict(backend_proxy_denied=denied,browser_denied=outside,page_errors=errors)))
            browser.close()
            print("PASS native same-lag local-shot motion and framing opt-out",ROOT,flush=True)
    finally:
        app.terminate()
        try:app.wait(10)
        except subprocess.TimeoutExpired:app.kill();app.wait()
        log.close();proxy.shutdown();proxy.server_close()
    assert all(hashlib.sha256(p.read_bytes()).hexdigest()==hashes[p.name] for p in (REF,RAW))


def replay(evidence):
    """Exact saved native project replay. Only after export terminal result,
    run No zoom in separate native generation to compare source geometry."""
    evidence=pathlib.Path(evidence);src=evidence/"replay-data"
    manifest={name:digest for digest,name in (line.strip().split(maxsplit=1) for line in (evidence/"manifest.sha256").read_text().splitlines() if line.strip())}
    for path in src.rglob("*"):
        if path.is_file():
            name="./"+str(path.relative_to(evidence));assert hashlib.sha256(path.read_bytes()).hexdigest()==manifest[name],name
    hashes=fixtures();fixture.OUTSEC=24
    shutil.copytree(src,fixture.DATA)
    raw_frames=np.frombuffer(fixture.ff("-i",RAW,"-an","-pix_fmt","rgb24","-f","rawvideo","pipe:1"),np.uint8).reshape(-1,H,W,3)
    env=dict(os.environ,EG_DATA=str(fixture.DATA),EG_PORT=str(fixture.PORT),EG_OPEN_BROWSER="0")
    for k in list(env):
        if k.startswith("EG_ACTION_") or k in {"EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_ELEVENLABS_API_KEY","EG_ALLOW_MCP"}:env.pop(k,None)
    proxy,denied=deny_proxy(env)
    log=(ROOT/"native-motion-replay.log").open("w");app=subprocess.Popen([fixture.BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
    failure=None
    try:
        for _ in range(150):
            try:fixture.TOKEN=fixture.req("/api/session",context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("native replay server unavailable")
        with sync_playwright() as pw:
            opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            def route(r):
                u=r.request.url
                if u.startswith(("http:","https:")) and not u.startswith(fixture.BASE+"/"):outside.append(u);r.abort()
                else:r.continue_()
            page.route("**/*",route)
            page.goto(fixture.BASE);p=fixture.state()["project"]
            expected=json.loads((evidence/"project-before-export.json").read_text())["project"];assert p==expected
            page.wait_for_selector(f'.clip[data-id="{p["clips"][0]["id"]}"]')
            profile=p["reference_edit"]["profile"];assets={a["id"]:a for a in p["assets"]}
            raw=assets[p["reference_edit"]["raw_asset_id"]];ref=assets[p["reference_edit"]["reference_asset_id"]]
            assert hashlib.sha256((fixture.DATA/raw["url"].lstrip("/")).read_bytes()).hexdigest()==hashes[RAW.name]
            assert hashlib.sha256((fixture.DATA/ref["url"].lstrip("/")).read_bytes()).hexdigest()==hashes[REF.name]
            metrics=fixture.check_project(p,raw,ref,profile,True);metrics.update(verify_motion(p))
            points=sample_points(p);proof,previews=preview_and_check(page,p,raw_frames,points);metrics["preview_picture_checks"]=proof
            try:metrics["export"]=strict_export(page,p,raw_frames,points,previews)
            except AssertionError as exc:
                failure=str(exc);metrics["export_failure"]=failure;print("Actual native export failure; checking No zoom plan independently",failure,flush=True)
            (ROOT/"motion-replay-metrics.json").write_text(json.dumps(metrics,indent=2))
            (ROOT/"motion-project.json").write_text(json.dumps(p,indent=2))
            # Recreate same source edit on the exact app, not a manual reset.
            page.locator("#duration").select_option("30");page.locator("#localDesign").select_option("reference_edit")
            page.locator("#referenceAsset").select_option(ref["id"]);page.locator("#referenceRaw").select_option(raw["id"])
            page.locator("#referencePreserveAudio").check()
            page.locator("#brief").fill("Original synthetic motion comparison. No zoom.")
            page.locator("#referenceAuthorized").check()
            before=fixture.state()
            with page.expect_request("**/api/generate") as sent:page.locator("#run").click()
            assert sent.value.post_data_json["preserve_original_audio"]
            q,events=fixture.wait_job(page,before)
            off=fixture.check_project(q,raw,ref,profile,True)
            assert all(not motion_keys(c) for c in clips(q))
            assert normalized(p)==normalized(q),"Motion opt-out changed canonical source/audio geometry"
            (ROOT/"optout-project.json").write_text(json.dumps(q,indent=2))
            (ROOT/"optout-metrics.json").write_text(json.dumps(off,indent=2))
            page.screenshot(path=str(ROOT/"optout-editor.png"))
            print("Actual No zoom canonical source/audio equality PASS",off,flush=True)
            assert not errors and not outside and not denied,(errors,outside,denied)
            (ROOT/"network-proof.json").write_text(json.dumps(dict(backend_proxy_denied=denied,browser_denied=outside,page_errors=errors)))
            browser.close()
    finally:
        app.terminate()
        try:app.wait(10)
        except subprocess.TimeoutExpired:app.kill();app.wait()
        log.close();proxy.shutdown();proxy.server_close()
    assert all(hashlib.sha256(p.read_bytes()).hexdigest()==hashes[p.name] for p in (REF,RAW))
    if failure:raise AssertionError(("Exact saved native export replay failed",failure,ROOT))
    print("PASS exact saved native motion export replay, No zoom and local network guards",ROOT,flush=True)

if __name__=="__main__":
    parser=argparse.ArgumentParser();parser.add_argument("--fixtures-only",action="store_true");parser.add_argument("--export",action="store_true");parser.add_argument("--longer",action="store_true",help="30s request / native 24s raw budget");parser.add_argument("--replay",help="exact saved local synthetic project evidence directory");args=parser.parse_args()
    if args.fixtures_only:print(fixtures(),ROOT)
    elif args.replay:replay(args.replay)
    else:run(args.export,args.longer)
