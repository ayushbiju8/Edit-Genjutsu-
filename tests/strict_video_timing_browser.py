"""Native strict video frame timing regression, original CFR/VFR fixtures.

Uses real local browser renderer + native encoder. Source timestamps are
independently decoded via FFprobe frames and source barcode pixels, not the
app's packet index alone. Repeated complete exports verify every plain
source frame and moving overlap, including intentional low-FPS/VFR repeats.
"""
import bisect,hashlib,json,os,pathlib,shutil,subprocess,tempfile,time,urllib.request
import numpy as np
from playwright.sync_api import sync_playwright
REPO=pathlib.Path(__file__).resolve().parents[1];BIN=os.environ["EG_TEST_BINARY"];CHROME=os.environ["EG_CHROMIUM"]
MODE=os.environ.get("EG_STRICT_FIXTURE","cfr");GUARD=os.environ.get("EG_STRICT_GUARD","");FRESH=os.environ.get("EG_STRICT_FRESH_RECOVERY","");NATIVE=os.environ.get("EG_STRICT_NATIVE_ORIGINAL","");MOVING=os.environ.get("EG_STRICT_MOVING","");PORT=int(os.environ.get("EG_TEST_PORT","17996"));BASE=f"http://127.0.0.1:{PORT}"
REPEAT=int(os.environ.get("EG_STRICT_REPEATS","2"));ROOT=pathlib.Path(tempfile.mkdtemp(prefix=f"eg-strict-{MODE}-"))
FPS=30;ID="ce00112233445566778899aabbccddee";W,H=320,180;DATA=ROOT/"data";DATA.mkdir();(DATA/"media").mkdir()
SRC=DATA/"media"/(ID+(".webm" if MODE in ("webm","webm25","webmvfr") else ".mp4"))
def ff(*args):return subprocess.check_output(["ffmpeg","-v","error",*map(str,args)])
def create():
    raw=ROOT/"source.rgb";base=ROOT/"source-cfr.mp4";yy,xx=np.mgrid[:H,:W];u=xx/W;v=yy/H
    with raw.open("wb") as f:
        for n in range(240):
            z=18*np.sin(2*np.pi*(u*5+v*3+n*.021))
            im=np.clip(np.asarray((65,125,168))[None,None,:]+z[:,:,None],0,255).astype(np.uint8)
            im[(u<.15)&(v<.15)]=(235,35,45);im[((u-(.5+.25*np.sin(n*.08)))**2+((v-.54)*H/W)**2)<.065**2]=(245,194,40)
            for bit in range(8):
                x=.2+.075*bit
                im[(u>=x)&(u<x+.075)&(v>.05)&(v<.19)]=(240,240,240) if (n>>bit)&1 else (16,16,16)
            f.write(im.tobytes())
    ff("-f","rawvideo","-pix_fmt","rgb24","-s",f"{W}x{H}","-r",FPS,"-i",raw,"-c:v","libx264","-crf",17,"-pix_fmt","yuv420p","-threads",1,base);raw.unlink()
    if MODE=="cfr":shutil.copy2(base,SRC)
    elif MODE=="vfr":
        ff("-i",base,"-vf","setpts=if(lt(N\\,40)\\,N*2\\,N+40)/(30*TB)","-fps_mode","vfr","-an","-c:v","libx264","-crf",17,"-pix_fmt","yuv420p","-threads",1,SRC)
    elif MODE in ("webm","webm25","webmvfr"):
        vf=["-vf","fps=25"] if MODE=="webm25" else (["-vf","setpts=if(lt(N\\,40)\\,N*2\\,N+40)/(30*TB)","-fps_mode","vfr"] if MODE=="webmvfr" else [])
        ff("-i",base,*vf,"-an","-c:v","libvpx","-deadline","realtime","-cpu-used",6,"-threads",1,"-pix_fmt","yuv420p","-crf",10,"-b:v","0",SRC)
    elif MODE=="origin":
        ff("-itsoffset","1.0","-i",base,"-map","0:v","-c:v","copy",SRC)
    elif MODE=="offset":
        # Audio starts at container 0, original video starts .4s later.
        # Audio is a non-musical calibration tone and not used in timeline.
        ff("-itsoffset","0.4","-i",base,"-f","lavfi","-i","sine=frequency=600:sample_rate=48000:duration=9","-map","0:v","-map","1:a","-c:v","copy","-c:a","aac","-t","9",SRC)
    else:raise ValueError(MODE)
    info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","V:0","-show_entries","frame=best_effort_timestamp_time:stream=start_time,duration:format=start_time,duration","-of","json",str(SRC)]))
    origin=float(info["format"].get("start_time",0));pts=[float(x["best_effort_timestamp_time"])-origin for x in info["frames"]]
    assert len(pts)>(180 if MODE=="webm25" else 200) and all(b>a for a,b in zip(pts,pts[1:])),pts
    duration=min(float(info["format"]["duration"]),float(info["streams"][0].get("duration",info["format"]["duration"]))+max(0.,float(info["streams"][0].get("start_time",origin))-origin))
    rawframes=np.frombuffer(ff("-i",SRC,"-an","-vsync","0","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1"),np.uint8).reshape(-1,H,W,3)
    assert len(rawframes)==len(pts),(len(rawframes),len(pts))
    offset=.4 if MODE=="offset" else 0.
    # Genuine moving-frame raw cross-dissolve for CFR; VFR uses an editable
    # Scene wipe with held boundary frames. All ordinary source frames exact.
    moving=MODE=="cfr" or MOVING=="1"
    clips=[dict(id="1"*32,track="Scenes",start=0,duration=2.,presentation="clean",style="ink",motion="none",text=""),
           dict(id="2"*32,track="Scenes",start=2.,duration=2.,presentation="clean",style="ink",motion="none",text="",transition=dict(kind="cut" if moving else "wipe_left",frames=0 if moving else 5)),
           dict(id="3"*32,track="Media",start=0,duration=2.,asset_id=ID,source_in=offset,style="media",motion="none",effects=dict(fit="contain",frame=False)),
           dict(id="4"*32,track="Media",start=1.6 if moving else 2.,duration=2.4 if moving else 2.,asset_id=ID,source_in=4.+offset,style="media",motion="none",effects=dict(fit="contain",frame=False))]
    if moving:
        clips[-1]["keyframes"]=[dict(property="opacity",frame=0,value=0.,curve=[.42,0.,.58,1.]),dict(property="opacity",frame=12,value=1.,curve=[0.,0.,1.,1.])]
    p=dict(revision=0,title="Original strict timing fixture",duration=4.,fps=30,width=1920,height=1080,brief="Synthetic original",assets=[dict(id=ID,name="Original calibration",kind="video",url="/media/"+SRC.name,duration=duration)],clips=clips)
    (DATA/"project.json").write_text(json.dumps(p))
    return p,pts,rawframes,origin
def levels(frame):
    return [float(np.mean(frame[21:24,round((.2375+.075*j)*W)-1:round((.2375+.075*j)*W)+2])) for j in range(8)]
def barcode(frame):return sum((int(x>105)<<j) for j,x in enumerate(levels(frame)))
def expected_idx(pts,time):
    # The browser seeks 1ms inside the rational frame boundary. Native
    # expected packet PTS must agree with independently decoded frame PTS.
    i=bisect.bisect_right(pts,time+.00125)-1;assert i>=0,(time,pts[0]);return i
def cubic(x):
    lo,hi=0.,1.
    for _ in range(30):
        u=(lo+hi)/2;q=3*(1-u)**2*u*.42+3*(1-u)*u*u*.58+u**3
        if q<x:lo=u
        else:hi=u
    u=(lo+hi)/2;return 3*(1-u)*u*u+u**3
def validate_movie(movie,p,pts,srcframes):
    info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(movie)]))["streams"][0]
    assert (info["width"],info["height"],int(info["nb_frames"]))==(1280,720,120),info
    ff("-i",movie,"-f","null","-")
    frames=np.frombuffer(ff("-i",movie,"-an","-vf","scale=320:180:flags=area","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1"),np.uint8).reshape(-1,H,W,3)
    assert len(frames)==120
    media=[c for c in p["clips"] if c["track"]=="Media"];moving=MODE=="cfr" or MOVING=="1"
    ordinary=[];mixed=[];repeats=0;prior=None
    for n,f in enumerate(frames):
        t=n/FPS
        active=[c for c in media if round(c["start"]*FPS)<=n<round((c["start"]+c["duration"])*FPS)]
        if moving and len(active)==2:
            indexes=[expected_idx(pts,c["source_in"]+t-c["start"]) for c in active]
            values=[np.asarray(levels(srcframes[i])) for i in indexes]
            alpha=cubic((n-48)/12)
            want=values[0]*(1-alpha)+values[1]*alpha
            got=np.asarray(levels(f));mae=float(np.mean(abs(want-got)))
            assert mae<16,(n,indexes,alpha,want.tolist(),got.tolist(),mae)
            mixed.append(dict(output=n,source_indices=indexes,alpha=alpha,barcode_level_mae=mae))
            continue
        if not moving and 55<=n<65:
            # Directional held-boundary composite: native strict renderer
            # also confirms both source seeks; no single source barcode.
            continue
        assert len(active)==1
        c=active[0];idx=expected_idx(pts,c["source_in"]+t-c["start"])
        want=barcode(srcframes[idx]);got=barcode(f)
        assert want==got,("wrong actual source frame",MODE,n,idx,pts[idx],want,got)
        if prior==idx:repeats+=1
        prior=idx;ordinary.append(dict(output=n,source_index=idx,source_pts=pts[idx],barcode=got))
    if MODE in ("vfr","webm25","webmvfr"):assert repeats>10,repeats
    if moving:assert len(mixed)==12
    return dict(frames=120,ordinary_exact=len(ordinary),legitimate_same_source_intervals=repeats,moving_overlap=mixed,ordinary=ordinary,
                sha256=hashlib.sha256(movie.read_bytes()).hexdigest())
def run():
    p,pts,raw,origin=create();app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(DATA),EG_PORT=str(PORT),EG_OPEN_BROWSER="0"),stdout=(ROOT/"native.log").open("w"))
    try:
        for _ in range(120):
            try:s=json.load(urllib.request.urlopen(BASE+"/api/state",timeout=2));break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("native app unavailable")
        assert s["project"]["title"]==p["title"],s["project"]
        with sync_playwright() as pw:
            b=pw.chromium.launch(executable_path=CHROME,headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            page=b.new_page(viewport={"width":1440,"height":900});errors=[];outside=[]
            if GUARD=="unsupported":
                page.add_init_script("HTMLVideoElement.prototype.requestVideoFrameCallback=undefined;HTMLVideoElement.prototype.cancelVideoFrameCallback=undefined")
            if GUARD in ("missing","malformed"):
                def corrupt(route):
                    response=route.fetch();payload=response.json()
                    if GUARD=="missing":payload.pop("video_timing",None)
                    else:payload["video_timing"][ID]["pts"]=[0.,.5,.1]
                    route.fulfill(response=response,json=payload)
                page.route(BASE+"/api/export",corrupt)
            page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
            page.goto(BASE);page.wait_for_selector(".clip")
            # Seek preview to unrelated raw time before export. Strict cache
            # must not accidentally inherit this preview presentation.
            page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",3.25)
            page.wait_for_timeout(900)
            if FRESH:
                # Fault injection only: suppress fresh presentation evidence
                # on original strict decoder 1 (or both). Any successful
                # export must come from actual native original decoder 2
                # and pass independent barcode/frame-index validation.
                page.evaluate("""(mode)=>{
                    const original=HTMLVideoElement.prototype.requestVideoFrameCallback;
                    const elements=new WeakSet();const state=window.__freshRecoveryTest={count:0,suppressed:0};
                    HTMLVideoElement.prototype.requestVideoFrameCallback=function(cb){
                        if(!this.getAttribute('src')&&!elements.has(this)){
                            elements.add(this);state.count++;this.__freshRecoveryNumber=state.count;
                        }
                        if(this.__freshRecoveryNumber&&(mode==='both'||this.__freshRecoveryNumber===1))
                            return original.call(this,()=>{state.suppressed++});
                        return original.call(this,cb);
                    };
                }""",FRESH)
            page.locator("#exportQuality").select_option("720p")
            if NATIVE:page.locator("#originalDecoder").select_option("native")
            elif FRESH or GUARD:page.locator("#originalDecoder").select_option("browser")
            native_acks=[]
            if NATIVE:
                page.on("response",lambda r:native_acks.append((r.status,r.headers.get("x-eg-source-index"))) if r.url.endswith("/original-frame") else None)
            results=[]
            if MODE=="origin":
                with page.expect_response(lambda r:r.url==BASE+"/api/export",timeout=60000) as response:page.locator("#export").click()
                r=response.value;assert r.status==400,(r.status,r.text())
                page.wait_for_function("!document.querySelector('#exportBox').hidden&&document.querySelector('#cancelExport').disabled",timeout=30000)
                assert "zero-based timestamps" in page.locator("#exportProgress").text_content()
                assert not list((DATA/"exports").glob("*.mp4")) and not list((DATA/"frames").glob("*/render.mp4"))
                assert not errors and not outside
                (ROOT/"origin-rejection.json").write_text(json.dumps(dict(origin=origin,error=r.json(),no_encoder_side_effect=True),indent=2))
                print("PASS unsupported nonzero origin refused before encoder",ROOT,flush=True);b.close();return
            if FRESH=="both":
                page.locator("#export").click()
                page.wait_for_function("!document.querySelector('#exportBox').hidden&&document.querySelector('#cancelExport').disabled",timeout=120000)
                msg=page.locator("#exportProgress").text_content()
                stat=page.evaluate("window.__freshRecoveryTest")
                assert "Fresh original decoder could not confirm" in msg,(msg,stat)
                assert stat["count"]==2 and stat["suppressed"]>0,stat
                assert page.locator("#resultLink").is_hidden() and not list((DATA/"exports").glob("*.mp4"))
                assert not errors and not outside
                (ROOT/"fresh-failure.json").write_text(json.dumps(dict(stat=stat,error=msg,no_committed_export=True),indent=2))
                print("PASS fresh decoder bounded failure",stat,ROOT,flush=True);b.close();return
            if GUARD:
                page.locator("#export").click()
                page.wait_for_function("!document.querySelector('#exportBox').hidden&&document.querySelector('#cancelExport').disabled",timeout=60000)
                msg=page.locator("#exportProgress").text_content()
                terms={"missing":"index missing","malformed":"timing is malformed","unsupported":"requires browser frame-presentation callbacks"}
                assert terms[GUARD] in msg,(GUARD,msg)
                assert page.locator("#resultLink").is_hidden() and not list((DATA/"exports").glob("*.mp4"))
                assert not list((DATA/"frames").glob("*/render.mp4"))
                assert not errors and not outside,(errors,outside)
                (ROOT/"guard-result.json").write_text(json.dumps(dict(guard=GUARD,error=msg,no_committed_export=True),indent=2))
                print("PASS actual native strict export guard",GUARD,msg,ROOT,flush=True);b.close();return
            for trial in range(REPEAT):
                old=page.locator("#resultLink").get_attribute("href") or "";start=time.monotonic()
                with page.expect_response(lambda r:r.url==BASE+"/api/export",timeout=60000) as response:page.locator("#export").click()
                r=response.value;assert r.ok,(r.status,r.text())
                result=r.json();timing=result["video_timing"][ID]
                assert abs(timing["origin"]-origin)<1e-6 and len(timing["pts"])==len(pts),(timing["origin"],origin,len(timing["pts"]),len(pts))
                assert max(abs(a-b) for a,b in zip(timing["pts"],pts))<1e-6
                if NATIVE:assert timing["native_original"]["width"]==W and timing["native_original"]["height"]==H
                page.wait_for_function("!document.querySelector('#exportBox').hidden&&document.querySelector('#cancelExport').disabled",timeout=300000)
                href=page.locator("#resultLink").get_attribute("href") or ""
                assert href!=old and not page.locator("#resultLink").is_hidden(),page.locator("#exportProgress").text_content()
                movie=DATA/href.lstrip("/");report=validate_movie(movie,p,pts,raw);report["seconds"]=time.monotonic()-start
                shutil.copy2(movie,ROOT/f"native-export-{trial+1}.mp4")
                results.append(report);print(MODE,"native trial",trial+1,{k:v for k,v in report.items() if k not in ("ordinary","moving_overlap")},flush=True)
                # Exercise backward preview seek before next strict export.
                page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",.35)
                page.wait_for_timeout(300)
            if NATIVE:
                assert len(native_acks)>=120 and all(status==200 and idx is not None for status,idx in native_acks),native_acks
                (ROOT/"native-original.json").write_text(json.dumps(dict(responses=native_acks),indent=2))
                print("PASS authenticated native original PNG frame responses",len(native_acks),flush=True)
            if FRESH:
                stat=page.evaluate("window.__freshRecoveryTest");assert stat["count"]==2 and stat["suppressed"]>0,stat
                (ROOT/"fresh-recovery.json").write_text(json.dumps(stat,indent=2));print("PASS actual fresh original decoder recovered",stat,flush=True)
            assert not errors and not outside,(errors,outside);b.close()
        (ROOT/"result.json").write_text(json.dumps(dict(mode=MODE,origin=origin,source_pts=pts,results=results),indent=2))
        print("PASS actual strict original video timing",MODE,ROOT,flush=True)
    finally:app.terminate();app.wait(10)
if __name__=="__main__":run()
