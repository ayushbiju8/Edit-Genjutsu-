"""Independent original synthetic reference-style edit acceptance.

Two distinct reference videos contain original graphic patterns and non-musical
calibration tones. The raw footage has a moving marker,
frame-index barcode and independent calibration waveform. Actual local
native import, analyze, generate, preview, encode and full decode only.
No model, protected media, external request, or authored per-edit timeline.
"""
import base64,hashlib,io,json,os,pathlib,subprocess,tempfile,time,urllib.error,urllib.request,wave
import numpy as np
from PIL import Image
from playwright.sync_api import sync_playwright

REPO=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(REPO/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17991"));BASE=f"http://127.0.0.1:{PORT}"
ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-reference-native-qa-"));DATA=ROOT/"data"
FPS=30;RATE=48000;RAWSEC=32;OUTSEC=15;TOKEN=None
REF_COLORS=[(225,38,45),(32,63,195),(215,200,55),(22,135,67),(125,28,171),(225,123,32),(35,194,183),(95,38,22),(230,110,170),(42,70,100)]
CORNER_COLORS=[(230,45,45),(45,210,67),(58,90,235),(230,208,45)]
RAW_PATH=ROOT/"raw-moving-calibration.mp4";FAST_PATH=ROOT/"fast-reference-original.mp4";SLOW_PATH=ROOT/"slow-reference-original.mp4"

def ff(*args):return subprocess.check_output(["ffmpeg","-v","error",*map(str,args)])
def write_wav(path,data):
    with wave.open(str(path),"wb") as w:w.setparams((1,2,RATE,len(data),"NONE","not compressed"));w.writeframes((np.clip(data,-.99,.99)*32767).astype("<i2").tobytes())
def make_video(path,seconds,portrait,shot_seconds=None,tone=0):
    W,H=(180,320) if portrait else (320,180)
    yy,xx=np.mgrid[:H,:W];u=xx/W;v=yy/H
    temp=path.with_suffix(".rgb");wav=path.with_suffix(".wav")
    with temp.open("wb") as f:
        for n in range(seconds*FPS):
            if shot_seconds is None:
                # Detailed moving background + unique source-frame barcode.
                # Dim stretches make genuine chronological cuts valuable.
                dim=(n/FPS%2.5)<.5
                stripe=15*np.sin(2*np.pi*(u*7+v*5+n*.006))+9*np.cos(2*np.pi*(u*3-v*7+n*.011))
                levels=np.array((42,88,111) if dim else (89,140,166))
                base=np.clip(levels[None,None,:]+stripe[:,:,None],0,255).astype(np.uint8)
                marker=((u-(.5+.20*np.sin(n*.055)))**2+((v-.53)*H/W)**2<.064**2)
                base[marker]=(238,177,75)
                # Always-visible raw-only four edge markers prove all raw
                # composition edges survived reference orientation contain.
                for j,(left,top) in enumerate(((0.,0.),(.84,0.),(0.,.84),(.84,.84))):
                    base[(u>=left)&(u<left+.16)&(v>=top)&(v<top+.16)]=CORNER_COLORS[j]
                # Encode 10-bit source frame number in high-contrast cells.
                for bit in range(10):
                    x=.2+.06*bit
                    base[(u>=x)&(u<x+.06)&(v>=.05)&(v<.19)]=(238,238,238) if (n>>bit)&1 else (17,17,17)
            else:
                k=int(n/(shot_seconds*FPS));col=np.array(REF_COLORS[k%len(REF_COLORS)])
                # Alternating strong scene histograms/edge orientations,
                # persistent each shot, not one-frame flashes.
                stripe=15*np.sin(2*np.pi*(u*(k%4+3)+v*(2+k%5)))
                base=np.clip(col[None,None,:]+stripe[:,:,None],0,255).astype(np.uint8)
                if k%2==0:base[(u>.13)&(u<.35)&(v>.2)&(v<.8)]=(245,245,245)
                else:base[(v>.13)&(v<.35)&(u>.2)&(u<.8)]=(17,17,17)
            f.write(base.tobytes())
    t=np.arange(seconds*RATE)/RATE
    if shot_seconds is None:
        # Non-musical calibration chirp uniquely identifies raw time.
        y=(.13*np.sin(2*np.pi*(205*t+1.85*t*t))+.028*np.sin(2*np.pi*410*t))*(.72+.28*np.sin(t*3.9)**2)
    else:
        # Reference-only test tone, deliberately outside raw audio band.
        y=.14*np.sin(2*np.pi*tone*t)*(.20+.80*(np.mod(t,shot_seconds)<.12))
    write_wav(wav,y)
    ff("-f","rawvideo","-pix_fmt","rgb24","-s",f"{W}x{H}","-r",FPS,"-i",temp,"-i",wav,"-c:v","libx264","-crf",17,"-pix_fmt","yuv420p","-threads",1,"-c:a","aac","-b:a","128k","-t",seconds,path)
    temp.unlink();wav.unlink()
    return hashlib.sha256(path.read_bytes()).hexdigest()
def req(path,data=None,auth=True,context=True):
    headers={}
    if TOKEN and auth:headers["X-EG-Token"]=TOKEN
    if TOKEN and context and path!="/api/state":headers["X-EG-Project"]=state()["project_id"]
    if data is not None:headers["Content-Type"]="application/json"
    with urllib.request.urlopen(urllib.request.Request(BASE+path,None if data is None else json.dumps(data).encode(),headers),timeout=120) as r:return json.load(r)
def state():return req("/api/state")
def reject(path,payload,auth=True):
    try:req(path,payload,auth=auth)
    except urllib.error.HTTPError as e:assert e.code in (400,403,409,422),(path,e.code,e.read());return
    raise AssertionError(("unexpected native success",path,payload))
def tr(p,k):return sorted((c for c in p["clips"] if c["track"]==k),key=lambda c:c["start"])
def frame(s):return round(float(s)*FPS)
def wait_job(page,before):
    seq=max([e["seq"] for e in before["events"]] or [0])
    for _ in range(500):
        page.wait_for_timeout(250);s=state();events=[e for e in s["events"] if e["seq"]>seq]
        if events and not s["running"]:break
    else:raise AssertionError("native generation timeout")
    assert not any(e["phase"]=="failed" for e in events),events
    page.wait_for_function("(r)=>!document.querySelector('#export').disabled&&document.querySelector('#revision').textContent.includes('r'+String(r))",arg=s["revision"],timeout=60000)
    page.wait_for_selector(f'.clip[data-id="{s["project"]["clips"][0]["id"]}"]')
    return s["project"],events
def verify_profile(profile,fast):
    required={"duration_seconds","display_aspect","landscape","sampling_fps","sample_count","cadence","look","raw_look","raw_look_sample_count","raw_look_sampled_seconds","audio"}
    assert required<=set(profile)<=required|{"transitions","rhythm","motion","muted_look"},profile
    if "muted_look" in profile:
        m=profile["muted_look"];assert set(m)=={"brightness","contrast","saturation","saturation_p75","usable_frames","total_frames"}
        assert 12<=m["usable_frames"]<=m["total_frames"]==profile["sample_count"] and m["usable_frames"]/m["total_frames"]>=.50
        assert 0<=m["saturation"]<=m["saturation_p75"]<=1 and 0<=m["brightness"]<=1 and 0<=m["contrast"]<=1
    if "motion" in profile:
        motion=profile["motion"];assert set(motion)=={"median","p75","usable_pairs","total_pairs"}
        assert 0<=motion["median"]<=motion["p75"]<=1 and 4<=motion["usable_pairs"]<=motion["total_pairs"]
    if "rhythm" in profile:
        rhythm=profile["rhythm"];assert set(rhythm)=={"cut_count","matched_cuts","chance_fraction","confidence"}
        assert rhythm["cut_count"]>=4 and rhythm["matched_cuts"]<=rhythm["cut_count"] and rhythm["confidence"]>=.35
    if (t:=profile.get("transitions")) is not None:
        assert set(t)=={"abrupt_candidates","fade_dip_candidates","dissolve_candidates","fractions","confidence"},t
        counts=[t[k] for k in ("abrupt_candidates","fade_dip_candidates","dissolve_candidates")]
        total=sum(counts);assert total>0 and 0.<t["confidence"]<=.85
        assert all(abs(f-n/total)<1e-6 for f,n in zip(t["fractions"],counts)),t
    c=profile["cadence"]
    assert set(c)=={"cut_candidates","median_shot_seconds","p25_shot_seconds","p75_shot_seconds","shots_per_minute","duration_fractions","confidence"}
    assert c["confidence"]>=.45 and c["cut_candidates"]>=(6 if fast else 2),c
    assert (.5<=c["median_shot_seconds"]<=1.3 if fast else 2.45<=c["median_shot_seconds"]<=4.0),c
    assert profile["landscape"]== (not fast),profile
    assert abs(profile["display_aspect"]-(9/16 if fast else 16/9))<.03
    assert profile["raw_look"],profile
    # Local coarse audio diagnostic downsamples to 2kHz. The slow
    # calibration tone is above Nyquist, so absence of diagnostic is
    # expected; no fabricated music/tempo estimate is required.
    if fast:assert profile["audio"],profile
    if profile["audio"] is not None:assert set(profile["audio"])=={"onset_events","onsets_per_second","median_interval_seconds","regularity"}
    for look in (profile["look"],profile["raw_look"]):assert set(look)=={"brightness","contrast","saturation","global_motion","motion_samples"}
    assert not any(x in json.dumps(profile).lower() for x in (".mp4","/media/","timestamp","waveform","reference_asset_id","raw_asset_id"))
    return c
def grade(profile):
    result=[]
    for k,lo,hi in (("brightness",.8,1.2),("contrast",.8,1.2),("saturation",.75,1.30)):
        source,target=profile["raw_look"][k],profile["look"][k]
        result.append(1. if source<.035 or target<.02 else min(hi,max(lo,1.+.60*(target/source-1.))))
    return result
def check_project(p,raw,reference,profile,preserve):
    fast=reference["name"]==FAST_PATH.name
    assert (p["width"],p["height"])==((1080,1920) if fast else (1920,1080)),p
    assert p["duration"]==OUTSEC and p["fps"]==FPS
    assert p["reference_edit"]==dict(reference_asset_id=reference["id"],raw_asset_id=raw["id"],profile=profile,preserve_original_audio=preserve)
    scenes=tr(p,"Scenes");media=tr(p,"Media");voices=tr(p,"Voice")
    assert len(scenes)==len(media)>1 and scenes[0]["start"]==0
    assert all(frame(a["start"])+frame(a["duration"])==frame(b["start"]) for a,b in zip(scenes,scenes[1:]))
    assert frame(scenes[-1]["start"])+frame(scenes[-1]["duration"])==OUTSEC*FPS
    assert all(c["track"] in ("Scenes","Media","Voice") for c in p["clips"])
    assert all(c["asset_id"]==raw["id"] and c["effects"]["fit"]=="contain" for c in media)
    assert all(frame(c["source_in"])>=0 and frame(c["source_in"])+frame(c["duration"])<=frame(raw["duration"]) for c in media)
    gaps=[frame(b["source_in"])-frame(a["source_in"])-frame(a["duration"]) for a,b in zip(media,media[1:])]
    assert all(g>=0 for g in gaps) and any(g>0 for g in gaps),gaps
    overlaps=[frame(s["start"])-frame(c["start"]) for s,c in zip(scenes,media)]
    assert all(o>=0 for o in overlaps) and sum(frame(c["duration"]) for c in media)-sum(overlaps)==OUTSEC*FPS
    for c,s in zip(media,scenes):assert frame(c["start"])+frame(c["duration"])==frame(s["start"])+frame(s["duration"])
    target=grade(profile)
    assert all(abs(c["effects"][k]-t)<1e-8 for c in media for k,t in zip(("brightness","contrast","saturation"),target))
    assert all(k["value"]<=1.+1e-7 for c in media for k in c["keyframes"] if k["property"]=="scale")
    # Slow cadence alone is not gradual transition evidence. A reliably
    # abrupt reference must remain direct-cut at either cadence.
    character=profile.get("transitions") or {}
    abrupt=character.get("confidence",0)>=.45 and character.get("fractions",[0])[0]>=.72
    if fast or abrupt:assert not any(overlaps),overlaps
    if preserve:
        assert len(voices)==len(media)
        assert all(all(frame(c[k])==frame(v[k]) for k in ("start","duration","source_in")) for c,v in zip(media,voices))
        assert len({v["asset_id"] for v in voices})==1
        asset=next(a for a in p["assets"] if a["id"]==voices[0]["asset_id"])
        assert asset["kind"]=="audio" and asset["url"].endswith("-original.wav")
        for i,o in enumerate(overlaps):
            if o:assert frame(voices[i]["fade_in"])==o and frame(voices[i-1]["fade_out"])==o
    else:assert not voices
    return dict(scenes=len(scenes),genuine_gaps=gaps,overlap_frames=overlaps,relative_grade=target)

def preview(page,k,size,expected,portrait):
    page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",k/FPS)
    # Native seek is asynchronous (cold video load may exceed one second).
    # Wait for the independent raw marker/source time, not the exported
    # frame or a relaxed pixel tolerance; bounded failure is still a bug.
    for _ in range(20):
        page.wait_for_timeout(400)
        raw=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
        im=np.asarray(Image.open(io.BytesIO(raw)).convert("RGB").resize(size,Image.Resampling.LANCZOS),np.int16)
        try:
            if abs(barcode(im,portrait)-expected)<=1:return im
        except AssertionError:pass
    Image.fromarray(im.astype(np.uint8)).save(ROOT/f"preview-unsettled-{k}.png")
    raise AssertionError(("native preview failed to settle at raw frame",k,expected))
def decode_audio(path):return np.frombuffer(ff("-i",path,"-vn","-ac",1,"-ar",RATE,"-f","s16le","pipe:1"),"<i2").astype(np.float32)/32768
def verify_audio(path,p):
    v=tr(p,"Voice");asset=next(a for a in p["assets"] if a["id"]==v[0]["asset_id"])
    source=decode_audio(DATA/asset["url"].lstrip("/"));out=decode_audio(path)
    original=decode_audio(RAW_PATH);common=min(len(source),len(original))
    orig_corr=float(np.dot(source[:common],original[:common])/np.sqrt(np.dot(source[:common],source[:common])*np.dot(original[:common],original[:common])))
    assert orig_corr>.99,orig_corr
    n=OUTSEC*RATE;assert len(out)>=n-2048
    # Reconstruct expected audio from actual native raw derivative, source
    # offsets, clip durations and complementary fade envelopes. FFmpeg
    # delay is millisecond-rounded; compare stable interiors and tolerate
    # small AAC/limiter differences, not source retiming or ref music.
    expected=np.zeros(n+1000,np.float32)
    for c in v:
        start=round(c["start"]*1000)*48;si=round(c["source_in"]*RATE);ln=round(c["duration"]*RATE)
        z=source[si:si+ln].copy()
        for key,increasing in (("fade_in",True),("fade_out",False)):
            count=round(c[key]*RATE)
            if count:
                if increasing:z[:count]*=np.linspace(0,1,count,endpoint=False)
                else:z[-count:]*=np.linspace(1,0,count,endpoint=False)
        expected[start:start+len(z)]+=z*c["volume"]
    a=expected[:min(n,len(out))];b=out[:len(a)]
    corr=float(np.dot(a,b)/np.sqrt(np.dot(a,a)*np.dot(b,b)))
    rms=float(np.sqrt(np.mean(b*b)));err=float(np.sqrt(np.mean((a-b)**2))/(np.sqrt(np.mean(a*a))+1e-8))
    assert corr>.92 and rms>.025 and err<.40,(corr,rms,err)
    spectrum=np.abs(np.fft.rfft(b*np.hanning(len(b))))**2;freq=np.fft.rfftfreq(len(b),1/RATE)
    band=lambda lo,hi:float(np.sum(spectrum[(freq>=lo)&(freq<=hi)]))
    ratio=(band(840,900)+band(1110,1170))/(band(180,500)+1e-9)
    assert ratio<.015 and np.max(abs(b))<.99,ratio
    return dict(correlation=corr,normalized_rms_error=err,rms=rms,reference_tone_power_ratio=ratio,raw_derivative_correlation=orig_corr)

def barcode(im,portrait):
    h,w=im.shape[:2];ratio=16/9
    # Raw is always 16:9, contained centered in both output aspects.
    # Account for the optional bounded scale <= 1 with ample-sized cells.
    rw=min(w,h*ratio);rh=rw/ratio;x0=(w-rw)/2;y0=(h-rh)/2
    samples=[]
    for j in range(10):
        x=round(x0+(.23+.06*j)*rw);y=round(y0+.12*rh)
        samples.append(float(np.mean(im[y-1:y+2,x-1:x+2])))
    bits=[x>110 for x in samples];n=sum(int(v)<<j for j,v in enumerate(bits))
    marker=[]
    for u,v in ((.08,.08),(.92,.08),(.08,.92),(.92,.92)):
        x=round(x0+u*rw);y=round(y0+v*rh)
        z=np.mean(im[max(0,y-1):y+2,max(0,x-1):x+2],axis=(0,1));marker.append(z)
    # Relative hue of each edge marker remains distinct despite grade.
    assert marker[0][0]>marker[0][1]*1.4 and marker[1][1]>marker[1][0]*1.4 and marker[2][2]>marker[2][0]*1.4 and marker[3][0]>marker[3][2]*1.4,(marker,samples)
    return n
def verify_dissolve_pixels(decoded,media):
    """Independent barcode proves blended actual raw source times."""
    rows=[]
    for a,b in zip(media,media[1:]):
        overlap=frame(a["start"])+frame(a["duration"])-frame(b["start"])
        if overlap<=0:continue
        k=frame(b["start"])+overlap//2
        s1=frame(a["source_in"])+k-frame(a["start"]);s2=frame(b["source_in"])+k-frame(b["start"])
        h,w=decoded[k].shape[:2];rw=min(w,h*16/9);rh=rw/(16/9);x0=(w-rw)/2;y0=(h-rh)/2
        mixed=[];common=[]
        for bit in range(10):
            x=round(x0+(.23+.06*bit)*rw);y=round(y0+.12*rh)
            z=float(decoded[k,y-1:y+2,x-1:x+2].mean());v1=(s1>>bit)&1;v2=(s2>>bit)&1
            if v1!=v2:
                assert 55<z<160,(k,bit,z,s1,s2);mixed.append((bit,z))
            else:
                assert (z>150 if v1 else z<60),(k,bit,z,s1,s2);common.append((bit,z))
        assert mixed
        rows.append(dict(frame=k,outgoing_source_frame=s1,incoming_source_frame=s2,mixed_bits=mixed,common_bits=common))
    return rows

def wait_strict_terminal(page,previous,timeout=600000):
    """Return actual native export success/failure, not success-only wait."""
    terminal=page.wait_for_function("""(old)=>{
      const result=document.querySelector('#resultLink'),box=document.querySelector('#exportBox'),
        cancel=document.querySelector('#cancelExport'),progress=document.querySelector('#exportProgress');
      const href=result.getAttribute('href');
      if(!result.hidden&&href&&href!==old)return {ok:true,href};
      if(!box.hidden&&result.hidden&&cancel.disabled&&progress.textContent.trim())
        return {ok:false,message:progress.textContent};
      return false;
    }""",arg=previous,timeout=timeout).json_value()
    return terminal

def export_and_check(page,p,metrics,label):
    portrait=p["height"]>p["width"];size=(180,320) if portrait else (320,180)
    media=tr(p,"Media");scenes=tr(p,"Scenes")
    keys=[]
    for c,s in zip(media,scenes):
        k=frame(s["start"]+s["duration"]*.55)
        active=[x for x in media if frame(x["start"])<=k<frame(x["start"])+frame(x["duration"])]
        if len(active)==1:keys.append((k,c))
    assert len(keys)>=len(scenes)-1
    previews={k:preview(page,k,size,frame(c["source_in"])+k-frame(c["start"]),portrait) for k,c in keys}
    page.screenshot(path=str(ROOT/(label+"-editor.png")))
    previous=page.locator("#resultLink").get_attribute("href") or ""
    page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
    terminal=wait_strict_terminal(page,previous)
    if not terminal["ok"]:
        page.screenshot(path=str(ROOT/(label+"-export-error.png")))
        raise AssertionError(("Strict native export stopped before publishing",label,terminal["message"]))
    movie=DATA/terminal["href"].lstrip("/")
    # Full decode and exact native output dimensions/duration.
    ff("-i",movie,"-f","null","-")
    info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(movie)]))["streams"]
    v=next(s for s in info if s["codec_type"]=="video")
    assert (v["width"],v["height"],int(v["nb_frames"]))==((720,1280,450) if portrait else (1280,720,450)),info
    assert any(s["codec_type"]=="audio" for s in info)
    raw=ff("-i",movie,"-an","-vf",f"scale={size[0]}:{size[1]}:flags=area","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1")
    decoded=np.frombuffer(raw,np.uint8).reshape(-1,size[1],size[0],3);assert len(decoded)==450
    checks=[]
    for k,c in keys:
        im=decoded[k];err=float(np.mean(abs(im.astype(np.int16)-previews[k])));assert err<15,(k,err)
        expected=frame(c["source_in"])+k-frame(c["start"])
        observed=barcode(im,portrait)
        assert abs(observed-expected)<=1,(k,expected,observed)
        checks.append(dict(frame=k,source_expected=expected,source_barcode=observed,preview_decode_mae=err))
    metrics.update(decoded_frames=450,preview_barcode_checks=checks,audio=verify_audio(movie,p),dissolve_pixel_checks=verify_dissolve_pixels(decoded,media))
    (ROOT/(label+"-project.json")).write_text(json.dumps(p,indent=2))
    (ROOT/(label+"-result.json")).write_text(json.dumps(metrics,indent=2))
    (ROOT/(label+"-export-path.txt")).write_text(str(movie))
    print(label,"native decode/markers/audio",metrics,flush=True)
def run():
    global TOKEN
    hashes={RAW_PATH:make_video(RAW_PATH,RAWSEC,False),
            FAST_PATH:make_video(FAST_PATH,8,True,.8,870),
            SLOW_PATH:make_video(SLOW_PATH,12,False,3,1140)}
    env=dict(os.environ,EG_DATA=str(DATA),EG_PORT=str(PORT),EG_OPEN_BROWSER="0")
    for k in ["EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY"]:env.pop(k,None)
    log=(ROOT/"native.log").open("w");app=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
    try:
        for _ in range(150):
            try:TOKEN=req("/api/session",context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("app unavailable")
        with sync_playwright() as pw:
            opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
            page.goto(BASE);page.locator("#import").set_input_files([str(FAST_PATH),str(SLOW_PATH),str(RAW_PATH)])
            for _ in range(200):
                page.wait_for_timeout(200);p=state()["project"]
                if len(p["assets"])==3:break
            else:raise AssertionError("import timeout")
            assets={a["name"]:a for a in p["assets"]};raw=assets[RAW_PATH.name];fast=assets[FAST_PATH.name];slow=assets[SLOW_PATH.name]
            p0=state();context=dict(project_id=p0["project_id"],revision=p0["revision"])
            sample=dict(reference_asset_id=fast["id"],footage_asset_id=raw["id"],reference_authorized=True,**context)
            reject("/api/reference/analyze",sample,auth=False)
            reject("/api/reference/analyze",{**sample,"reference_authorized":False})
            reject("/api/reference/analyze",{**sample,"footage_asset_id":fast["id"]})
            reject("/api/reference/analyze",{**sample,"revision":context["revision"]+1})
            reject("/api/reference/analyze",{**sample,"project_id":"wrong-project"})
            base=dict(provider="local",local_design="reference_edit",duration=15,brief="Original synthetic reference-style edit",reference_asset_id=fast["id"],footage_asset_id=raw["id"],reference_authorized=True,preserve_original_audio=True)
            reject("/api/generate",{**base,"reference_authorized":False})
            reject("/api/generate",{**base,"footage_asset_id":fast["id"]})
            assert state()["project"]==p0["project"]
            page.locator("#duration").select_option("15");page.locator("#brief").fill(base["brief"]);page.locator("#localDesign").select_option("reference_edit")
            def select_analyze(ref,preserve):
                page.locator("#referenceAsset").select_option(ref["id"]);page.locator("#referenceRaw").select_option(raw["id"])
                assert not page.locator("#referenceAuthorized").is_checked() or ref==slow
                if preserve:page.locator("#referencePreserveAudio").check()
                else:page.locator("#referencePreserveAudio").uncheck()
                page.locator("#referenceAuthorized").uncheck()
                assert page.locator("#referenceAnalyze").is_disabled() and page.locator("#run").is_disabled()
                assert not page.locator(f'#referenceRaw option[value="{ref["id"]}"]').count()
                page.locator("#referenceAuthorized").check();before=state()
                with page.expect_response("**/api/reference/analyze",timeout=120000) as analyzed:page.locator("#referenceAnalyze").click()
                ar=analyzed.value;assert ar.ok,(ar.status,ar.text())
                profile=ar.json()["profile"];verify_profile(profile,ref==fast)
                assert ar.request.post_data_json==dict(reference_asset_id=ref["id"],footage_asset_id=raw["id"],reference_authorized=True,project_id=before["project_id"],revision=before["revision"])
                page.wait_for_selector("#referenceProfile:visible");assert state()["project"]==before["project"]
                return profile
            def generate(ref,preserve,profile):
                before=state()
                with page.expect_request("**/api/generate") as sent:page.locator("#run").click()
                data=sent.value.post_data_json
                assert data["reference_asset_id"]==ref["id"] and data["footage_asset_id"]==raw["id"] and data["reference_authorized"] and data["preserve_original_audio"]==preserve
                assert not data.get("visual_asset_ids") and not data.get("audio_roles") and not data.get("share_asset_labels")
                p,events=wait_job(page,before)
                metrics=check_project(p,raw,ref,profile,preserve)
                print("native profile",ref["name"],profile,"actual",metrics,flush=True)
                return p,metrics
            fp=select_analyze(fast,True);page.screenshot(path=str(ROOT/"reference-profile-fast.png"))
            fast_p,fast_metrics=generate(fast,True,fp)
            export_and_check(page,fast_p,fast_metrics,"fast")
            sp=select_analyze(slow,True);page.screenshot(path=str(ROOT/"reference-profile-slow.png"))
            slow_p,slow_metrics=generate(slow,True,sp)
            assert fast_metrics["scenes"]>slow_metrics["scenes"],(fast_metrics,slow_metrics)
            assert sum(g>0 for g in fast_metrics["genuine_gaps"])>sum(g>0 for g in slow_metrics["genuine_gaps"])
            export_and_check(page,slow_p,slow_metrics,"slow")
            # Existing UI opt-out: same raw/reference, no source or reference
            # audio copied into current timeline.
            page.locator("#referencePreserveAudio").uncheck()
            if not page.locator("#referenceAuthorized").is_checked():page.locator("#referenceAuthorized").check()
            muted,mm=generate(slow,False,sp)
            assert not tr(muted,"Voice")
            signature=lambda q:[tuple(c[k] for k in ("start","duration","source_in","asset_id")) for c in tr(q,"Media")]
            assert signature(muted)==signature(slow_p)
            equiv=lambda q:{k:v for k,v in q.items() if k!="revision"}
            rev=state()["revision"];page.locator("#undo").click()
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=rev+1)
            assert equiv(state()["project"])==equiv(slow_p)
            rev=state()["revision"];page.locator("#redo").click()
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=rev+1)
            assert equiv(state()["project"])==equiv(muted)
            print("native one-step mute undo/redo exact PASS",flush=True)
            assert not errors and not outside,(errors,outside)
            browser.close()
            print("PASS native fast/slow same raw, actual distinct cut density, orientation, raw-only timing/audio and mute",ROOT,flush=True)
    finally:app.terminate();app.wait(10);log.close()
    assert all(hashlib.sha256(path.read_bytes()).hexdigest()==digest for path,digest in hashes.items())
if __name__=="__main__":run()
