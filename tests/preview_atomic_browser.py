"""Actual Chromium native baseline/candidate preview synchronization and parity.

Both apps load the same original local synthetic calibration footage and
validated test timeline. The browser temporarily holds/aborts the *actual*
native file request only to reproduce deterministic decoder wait/failure;
no replacement media, model or network service. The strict native encoder
renders both complete 120-frame timelines and decoded frame hashes compare.
"""
import base64,hashlib,json,os,pathlib,shutil,subprocess,tempfile,time,urllib.request
import numpy as np
from playwright.sync_api import sync_playwright

REPO=pathlib.Path(__file__).resolve().parents[1]
BASE_BIN=os.environ["EG_PREVIEW_BASE_BINARY"]
NEW_BIN=os.environ.get("EG_TEST_BINARY",str(REPO/"target/debug/edit-genjutsu"))
CHROME=os.environ["EG_CHROMIUM"];PORT=int(os.environ.get("EG_TEST_PORT","17994"));BASE=f"http://127.0.0.1:{PORT}"
ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-preview-atomic-qa-"))
SRC=ROOT/"synthetic-preview.mp4";ID="ce00112233445566778899aabbccddee"
W,H=320,180;FPS=30;DURATION=4;SOURCE_DURATION=8

def source():
    raw=SRC.with_suffix(".rgb");yy,xx=np.mgrid[:H,:W];u=xx/W;v=yy/H
    with raw.open("wb") as f:
        for n in range(SOURCE_DURATION*FPS):
            stripe=24*np.sin(2*np.pi*(u*5+v*3+n*.012))
            im=np.clip(np.array((72,130,167))[None,None,:]+stripe[:,:,None],0,255).astype(np.uint8)
            im[(u<.15)&(v<.15)]=(235,35,45)
            im[((u-(.5+.2*np.sin(n*.1)))**2+((v-.54)*H/W)**2)<.067**2]=(242,192,40)
            for bit in range(8):
                x=.2+.075*bit
                im[(u>=x)&(u<x+.075)&(v>.05)&(v<.19)]=(240,240,240) if (n>>bit)&1 else (16,16,16)
            f.write(im.tobytes())
    subprocess.run(["ffmpeg","-v","error","-f","rawvideo","-pix_fmt","rgb24","-s",f"{W}x{H}","-r",str(FPS),"-i",str(raw),"-c:v","libx264","-crf","17","-pix_fmt","yuv420p","-threads","1",str(SRC)],check=True)
    raw.unlink()
def seeded(path):
    path.mkdir();(path/"media").mkdir();shutil.copy2(SRC,path/"media"/(ID+".mp4"))
    clips=[]
    for n,(start,offset) in enumerate(((0,0),(2,4))):
        clips.append(dict(id=f"{n+1:032x}",track="Scenes",start=start,duration=2.,presentation="clean",style="ink",motion="none",color="#c2ee72",text="",
                          transition=dict(kind="wipe_left" if n else "cut",frames=5 if n else 0)))
        clips.append(dict(id=f"{n+11:032x}",track="Media",start=start,duration=2.,asset_id=ID,source_in=offset,style="media",motion="none",color="#c2ee72",
                          effects=dict(fit="contain",frame=False,brightness=.94,contrast=1.03,saturation=1.02)))
    project=dict(revision=0,title="Original synthetic preview QA",duration=4.,fps=30,width=1920,height=1080,brief="Original local preview fixture",
                 assets=[dict(id=ID,name=SRC.name,kind="video",url="/media/"+ID+".mp4",duration=8.)],clips=clips)
    (path/"project.json").write_text(json.dumps(project))
    return project
# Instrument only the visible Canvas publication. We never alter drawing or
# source bytes; it observes real browser drawImage after the native compositor.
INIT="""
(()=>{
 const sig=()=>{
  const c=document.querySelector('#canvas'),ctx=c.getContext('2d'),w=c.width,h=c.height;
  if(!w||!h)return {width:w,height:h,frame:null,loaded:false};
  const rgb=(x,y)=>Array.from(ctx.getImageData(Math.round(x*w),Math.round(y*h),1,1).data).slice(0,3);
  const red=rgb(.075,.075),center=rgb(.5,.54),loaded=red[0]>140&&red[0]>red[1]*1.5&&red[0]>red[2]*1.5;
  let frame=0;
  for(let bit=0;bit<8;bit++){const v=rgb(.2375+.075*bit,.12);if(v.reduce((a,b)=>a+b)/3>105)frame+=1<<bit}
  const p=document.querySelector('#previewFrame'),note=document.querySelector('#previewNotice');
  const display=note?getComputedStyle(note).display:null,visible=!!note&&display!=='none'&&getComputedStyle(note).visibility!=='hidden';
  return {width:w,height:h,frame:loaded?frame:null,loaded,black:red.concat(center).every(x=>x===0),
   red,center,request:document.querySelector('#timecode')?.textContent||'',
   state:p?.dataset.previewState||null,shown:p?.dataset.previewFrame||null,
   notice:visible?note.textContent:null,notice_display:display,notice_visible:visible,cover:!!(visible&&note.classList.contains('cover'))}
 };
 window.egPreviewSignature=sig;window.egPreviewPublications=[];
 const orig=CanvasRenderingContext2D.prototype.drawImage;
 CanvasRenderingContext2D.prototype.drawImage=function(...args){
  const r=orig.apply(this,args);
  if(this.canvas.id==='canvas'){
   try{window.egPreviewPublications.push({ms:performance.now(),...sig()})}catch{}
  }
  return r;
 };
})();
"""
def snapshot(page):return page.evaluate("window.egPreviewSignature()")
def seek(page,k):page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",k/FPS)
def wait_frame(page,k,width=None):
    page.wait_for_function("({k,width})=>{const s=window.egPreviewSignature();return s.loaded&&s.frame===k&&(!width||s.width===width)}",arg=dict(k=k,width=width),timeout=20000)
    return snapshot(page)
def run(label,binary,patched):
    out=ROOT/label;out.mkdir();data=out/"data";seeded(data)
    process=subprocess.Popen([binary],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT),EG_OPEN_BROWSER="0"),stdout=(out/"native.log").open("w"))
    try:
        for _ in range(150):
            try:st=json.load(urllib.request.urlopen(BASE+"/api/state",timeout=2));break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("native app unavailable")
        assert st["project"]["title"]=="Original synthetic preview QA" and st["project"]["width"]==1920
        with sync_playwright() as pw:
            browser=pw.chromium.launch(executable_path=CHROME,headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            page=browser.new_page(viewport={"width":1440,"height":900});page.add_init_script(INIT)
            errors=[];outside=[];held=[];hold=True
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
            def media_route(route):
                if hold:held.append(route)
                else:route.continue_()
            page.route("**/media/"+ID+".mp4",media_route)
            page.goto(BASE,wait_until="domcontentloaded");page.wait_for_selector(".clip")
            for _ in range(80):
                page.wait_for_timeout(100)
                if held:break
            assert held,"actual native source request did not arrive"
            cold=snapshot(page);page.screenshot(path=str(out/"cold-pending.png"))
            if patched:
                assert cold["state"]=="loading" and cold["notice"] and cold["cover"] and cold["notice_display"]=="grid",cold
                assert page.locator("#previewAspect").text_content()=="16:9"
            else:assert cold["black"] and cold["notice"] is None,cold
            # Release the same native bytes; no fixture media response is mocked.
            hold=False;t0=time.monotonic()
            for route in held:route.continue_()
            ready=wait_frame(page,0,960);cold_settle=(time.monotonic()-t0)*1000
            if patched:assert not ready["notice_visible"] and ready["notice_display"]=="none",ready
            page.locator("#canvas").screenshot(path=str(out/"cold-ready.png"))
            (out/"cold-ready-canvas.png").write_bytes(base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1]))
            # Two stopped scrubs in a single actual UI event turn. Record
            # compositor publication, not merely playhead label.
            page.evaluate("""()=>{window.egPreviewPublications=[];const e=document.querySelector('#scrub');for(const k of [23,45]){e.value=k/30;e.dispatchEvent(new Event('input'))}}""")
            wait_frame(page,45,960);page.wait_for_timeout(100)
            publishes=page.evaluate("window.egPreviewPublications")
            source_frames=[v["frame"] for v in publishes if v["loaded"]]
            assert source_frames and source_frames[-1]==45,publishes
            stale=[v for v in source_frames if v not in (0,45)]
            if patched:assert not stale,publishes
            # Changing quality previously synchronously resized/cleared the
            # visible canvas. Inspect the same event task before async seek.
            quality=page.evaluate("""()=>{const before=window.egPreviewSignature(),s=document.querySelector('#previewQuality');s.value='810';s.dispatchEvent(new Event('change'));return {before,immediate:window.egPreviewSignature()}}""")
            after=quality["immediate"]
            if patched:assert after["loaded"] and after["frame"]==45 and after["width"]==960 and after["notice"] and not after["cover"],quality
            else:assert after["black"] and after["width"]==1440,quality
            page.screenshot(path=str(out/"quality-pending.png"))
            high=wait_frame(page,45,1440)
            if patched:assert not high["notice_visible"] and high["notice_display"]=="none",high
            page.locator("#canvas").screenshot(path=str(out/"quality-ready.png"))
            (out/"quality-ready-canvas.png").write_bytes(base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1]))
            # Actual strict native renderer/encoder, same source and two
            # Scene clips with a composite wipe. Compare each decoded frame.
            page.locator("#exportQuality").select_option("720p")
            t=time.monotonic();page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=300000)
            elapsed=time.monotonic()-t
            mp4=data/page.locator("#resultLink").get_attribute("href").lstrip("/")
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(mp4)]))["streams"][0]
            assert (info["width"],info["height"],int(info["nb_frames"]))==(1280,720,120),info
            subprocess.run(["ffmpeg","-v","error","-i",str(mp4),"-f","null","-"],check=True)
            hashes=subprocess.check_output(["ffmpeg","-v","error","-i",str(mp4),"-an","-f","framemd5","pipe:1"]).decode()
            assert len([s for s in hashes.splitlines() if s and not s.startswith("#")])==120
            (out/"decoded-framemd5.txt").write_text(hashes)
            # Native candidate correctness is independent of baseline
            # nondeterminism: source barcode on every nontransition frame.
            pixels=np.frombuffer(subprocess.check_output(["ffmpeg","-v","error","-i",str(mp4),"-an","-vf","scale=320:180:flags=area","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]),np.uint8).reshape(-1,180,320,3)
            timing_errors=[]
            for n,img in enumerate(pixels):
                if 55<=n<65:continue
                expected=n if n<60 else n+60
                observed=sum(int(float(img[22,round((.2375+.075*j)*320)].mean())>105)<<j for j in range(8))
                if observed!=expected:timing_errors.append(dict(frame=n,expected=expected,observed=observed))
            if patched:assert not timing_errors,timing_errors
            shutil.copy2(mp4,out/"native-export.mp4")
            assert not errors and not outside,(errors,outside)
            # Explicit unavailable-source variant: abort only actual native
            # file request, never invent a replacement frame.
            # Reuse the actual page after a full reload; single-process
            # headless Chromium cannot safely create a second context.
            failed=page;failed.unroute("**/media/"+ID+".mp4")
            failed.route("**/media/"+ID+".mp4",lambda route:route.abort())
            failed.reload(wait_until="domcontentloaded");failed.wait_for_selector(".clip")
            if patched:failed.wait_for_function("document.querySelector('#previewFrame').dataset.previewState==='error'",timeout=15000)
            else:failed.wait_for_timeout(1500)
            error=snapshot(failed);failed.screenshot(path=str(out/"unavailable-source.png"))
            if patched:assert error["state"]=="error" and error["cover"] and error["notice_display"]=="grid" and "unavailable" in error["notice"].lower() and not error["loaded"],error
            browser.close()
        result=dict(cold_pending=cold,cold_ready=ready,cold_release_to_ready_ms=cold_settle,
                    rapid_scrub_publications=publishes,stale_source_publications=stale,
                    quality_switch=quality,quality_ready=high,unavailable_source=error,
                    export_seconds=elapsed,export_fps=120/elapsed,frames=120,raw_timing_errors=timing_errors,
                    mp4_sha256=hashlib.sha256((out/"native-export.mp4").read_bytes()).hexdigest(),
                    framehash_sha256=hashlib.sha256(hashes.encode()).hexdigest())
        (out/"result.json").write_text(json.dumps(result,indent=2));print(label,json.dumps(result),flush=True);return result
    finally:process.terminate();process.wait(timeout=10)
def main():
    source();a=run("baseline",BASE_BIN,False);b=run("candidate",NEW_BIN,True)
    assert not b["raw_timing_errors"]
    # Known v21 strict seek race may differ from corrected candidate. Do
    # not force parity to a demonstrably incorrect baseline frame.
    for name in ("cold-ready-canvas.png","quality-ready-canvas.png"):
        from PIL import Image
        x=np.asarray(Image.open(ROOT/"baseline"/name).convert("RGB"));y=np.asarray(Image.open(ROOT/"candidate"/name).convert("RGB"))
        assert x.shape==y.shape and np.array_equal(x,y),name
    (ROOT/"summary.json").write_text(json.dumps(dict(baseline=a,candidate=b,decoded_frames_identical=a["framehash_sha256"]==b["framehash_sha256"],settled_preview_pixels_identical=True,
        mp4_bytes_identical=a["mp4_sha256"]==b["mp4_sha256"]),indent=2))
    print("PASS actual native cold/error/quality/rapid-scrub UX, exact settled Canvas and candidate source timing",ROOT,flush=True)
if __name__=="__main__":main()
