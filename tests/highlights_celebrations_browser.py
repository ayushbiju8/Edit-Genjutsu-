"""Native birthday celebration acceptance on original synthetic moving footage only.
No hand-authored edit decisions, private video, fake media, or model/network calls.
Requires actual candidate binary, FFmpeg, Pillow, NumPy, Playwright, Chromium.
"""
import base64,hashlib,io,json,os,pathlib,subprocess,tempfile,time,urllib.request,wave
from collections import Counter
import numpy as np
from PIL import Image
from playwright.sync_api import sync_playwright

REPO=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(REPO/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_QA_PORT","17958"));BASE=f"http://127.0.0.1:{PORT}"
ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-native-celebration-qa-"))
STYLES={f"celebrate_{s}" for s in ("balloons","confetti","glow","sticker","sparkle")}
FPS=30
def ff(*args):return subprocess.check_output(["ffmpeg","-v","error",*map(str,args)])
def get():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=5))
def source(path,duration,portrait):
 W,H=(180,320) if portrait else (320,180)
 # Landscape long fixture has a deliberately weak span to force separate
 # chronological source shots; portrait short fixture stays continuously used.
 yy,xx=np.mgrid[:H,:W];u=xx/W;v=yy/H
 raw=path.with_suffix(".rgb");wav=path.with_suffix(".wav")
 with raw.open("wb") as f:
  for n in range(duration*FPS):
   if duration>15 and 7<=n/FPS<11:
    frame=np.full((H,W,3),18,np.uint8)
   else:
    base=np.zeros((H,W,3),np.uint8)
    # Neutral blue background, with detail over the whole frame, and a
    # bright moving marker in the central region. This lets us distinguish
    # moving source content from edge decoration and detect covering faces
    # geometrically without any private people or imagery.
    c1=8*np.sin(2*np.pi*u*8);c2=9*np.cos(2*np.pi*v*7)
    for c,level in enumerate((54,96,145)):base[:,:,c]=np.clip(level+c1+c2+((n//3)%5)*2,0,255)
    # Moderately moving horizontal pattern in edge/interior; grading changes
    # are identical in the decorated and no-effect reference.
    stripe=((xx+n*4)%71<11)&(v>.13)&(v<.80)
    base[stripe]=(80,132,185)
    marker=(u-(.50+.11*np.sin(n*.19)))**2+((v-.48)*H/W)**2 < .039**2
    base[marker]=(233,218,72)
    frame=base
   f.write(frame.tobytes())
 rate=48000;t=np.arange(duration*rate)/rate; rng=np.random.default_rng(13)
 y=(.10*np.sin(2*np.pi*(190*t+3*t*t))+.035*np.sin(2*np.pi*433*t)+.008*rng.standard_normal(len(t)))
 with wave.open(str(wav),"wb") as w:
  w.setparams((1,2,rate,len(t),"NONE","not compressed"));w.writeframes((y*32767).astype("<i2").tobytes())
 ff("-f","rawvideo","-pix_fmt","rgb24","-s",f"{W}x{H}","-r",FPS,"-i",raw,"-i",wav,"-c:v","libx264","-crf",17,"-pix_fmt","yuv420p","-threads",1,"-c:a","aac","-t",duration,path);raw.unlink()
 return (W,H,hashlib.sha256(path.read_bytes()).hexdigest())
def track(p,track):return sorted((c for c in p["clips"] if c["track"]==track),key=lambda c:c["start"])
def end(c):return c["start"]+c["duration"]
def effects(p):return [c for c in p["clips"] if c["track"]=="Graphics" and c["style"] in STYLES]
def title(p):return [c for c in p["clips"] if c["track"]=="Graphics" and c["style"] not in STYLES]
def signature(p):
 ids={a["id"]:a for a in p["assets"]}
 def v(c):
  out={k:c[k] for k in ('start','duration','source_in','volume','fade_in','fade_out','keyframes','effects','transition','motion')}
  out["asset_kind"]=ids[c["asset_id"]]["kind"] if c.get("asset_id") else ""
  return out
 return [[v(c) for c in track(p,k)] for k in ("Scenes","Media","Voice")]
def validate(p,portrait,decorations,source):
 fps=p["fps"];assert fps==FPS and p["width"]== (1080 if portrait else 1920) and p["height"]==(1920 if portrait else 1080),p
 scenes=track(p,"Scenes");media=track(p,"Media");voice=track(p,"Voice");fx=effects(p)
 assert len(scenes)==len(media)==len(voice)>0
 assert scenes[0]["start"]==0 and abs(end(scenes[-1])-p["duration"])<1e-7
 assert all(abs(end(a)-b["start"])<1e-7 for a,b in zip(scenes,scenes[1:]))
 assert all(m["asset_id"]==source["id"] and m["source_in"]>=0 and m["source_in"]+m["duration"]<=source["duration"]+1e-6 for m in media)
 assert all(a["source_in"]+a["duration"]<=b["source_in"]+1e-7 for a,b in zip(media,media[1:]))
 assert all(all(abs(m[k]-v[k])<1e-7 for k in ('start','duration','source_in')) for m,v in zip(media,voice))
 assert all(abs(end(m)-end(s))<1e-7 for m,s in zip(media,scenes))
 # Existing moving-dissolve union, not summed overlap duration.
 overlaps=[max(0,scenes[i]["start"]-m["start"]) for i,m in enumerate(media)]
 assert abs(sum(c["duration"] for c in media)-sum(overlaps)-p["duration"])<1e-6
 for i,h in enumerate(overlaps):
  if h>1e-7:
   assert abs(voice[i]["fade_in"]-h)<1e-7 and abs(voice[i-1]["fade_out"]-h)<1e-7
 assert len([a for a in p["assets"] if a["kind"]=="video"])==1
 audio_assets=[a for a in p["assets"] if a["kind"]=="audio"]
 # Previous original-audio derivatives remain in history for undo; only
 # the current Voice lane must reference one genuine derived original.
 assert audio_assets and all(a["url"].endswith("-original.wav") for a in audio_assets)
 assert len({v["asset_id"] for v in voice})==1
 assert all(v["asset_id"] in {a["id"] for a in audio_assets} for v in voice)
 assert not any(a.get("source") for a in p["assets"])
 assert all(c["track"] in ("Scenes","Media","Voice","Graphics") for c in p["clips"])
 assert bool(fx)==decorations,fx
 if decorations:
  assert {c["style"] for c in fx}>={"celebrate_balloons","celebrate_confetti","celebrate_glow","celebrate_sticker"},Counter(c["style"] for c in fx)
  assert len(fx)<=12
  for c in fx:
   assert c["start"]>=0 and end(c)<=p["duration"]+1e-7 and 0<c["duration"]<=2.5
   assert c["asset_id"]=="" and not c.get("graphic") and not c.get("diagram")
   k=[k for k in c["keyframes"] if k["property"]=="opacity"]
   assert len(k)>=2 and 0<=min(a["value"] for a in k)<max(a["value"] for a in k)<=1,(c,k)
  for style in ("celebrate_balloons","celebrate_glow"):
   st=[c for c in fx if c["style"]==style]
   assert any(c["start"]<.3 for c in st) and any(end(c)>p["duration"]-.3 for c in st),(style,st)
  assert len([c for c in fx if 2.5<c["start"]<p["duration"]-2.5])<=4
 return fx,overlaps
def capture(page,p,k,small):
 page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",k/p["fps"])
 page.wait_for_timeout(600)
 raw=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
 im=Image.open(io.BytesIO(raw)).convert("RGB")
 return np.asarray(im.resize(small,Image.Resampling.LANCZOS),dtype=np.int16)
def rgb_frames(path,size):
 W,H=size;raw=ff("-i",path,"-an","-vf",f"scale={W}:{H}:flags=area","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1")
 return np.frombuffer(raw,dtype=np.uint8).reshape(-1,H,W,3)
def area(im,r):
 h,w=im.shape[:2];x1,y1,x2,y2=r
 return im[round(y1*h):round(y2*h),round(x1*w):round(x2*w)]
def pixel_qa(p,decorated,baseline,render,out):
 chosen=sorted(decorated)
 rows=[];residuals={}
 for k in chosen:
  a=decorated[k];b=baseline[k];f=render[k].astype(np.int16)
  whole=float(np.mean(np.abs(a-f)))
  center=float(np.mean(np.abs(area(a,(.28,.24,.72,.58))-area(b,(.28,.24,.72,.58)))))
  diff=np.abs(a-b); residuals[k]=a-b
  coverage=float(np.mean(np.max(diff,axis=-1)>18))
  top_coverage=float(np.mean(np.max(area(diff,(0.,0.,1.,.20)),axis=-1)>18))
  assert whole<9.5,(k,whole)
  assert center<7.5,(k,center)
  assert np.mean(f)>20,(k,"unexpected black frame")
  rows.append(dict(frame=k,preview_decode_mae=whole,center_source_mae=center,decorated_pixel_fraction=coverage,top_edge_decorated_fraction=top_coverage))
 assert max(r["top_edge_decorated_fraction"] for r in rows)>.025,rows
 # The effect residual subtracts the same moving reference, so differences
 # between neighboring samples indicate changing decoration rather than
 # source motion. Alpha entrance/exit and procedural trajectories can both
 # cause residual changes; don't infer object tracking from those changes.
 intro=[k for k in chosen if .35<k/p["fps"]<1.4]
 assert len(intro)>=2
 residual_change=float(np.mean(np.abs(area(residuals[intro[0]]-residuals[intro[-1]],(0,0,1,.20)))))
 assert residual_change>1.2,(intro,residual_change)
 evidence=dict(decoded=p["duration"]*p["fps"],frames=rows,intro_effect_residual_mae=residual_change)
 (out/"pixel-check.json").write_text(json.dumps(evidence,indent=2));print(json.dumps(evidence),flush=True)
def run(name,duration,portrait):
 out=ROOT/name;out.mkdir();data=out/"data";src=out/"source.mp4";W,H,digest=source(src,duration,portrait)
 env=dict(os.environ)
 for k in list(env):
  if k.startswith("EG_ACTION_"):env.pop(k)
 env.update(EG_DATA=str(data),EG_PORT=str(PORT),EG_OPEN_BROWSER="0",EG_LLM_URL="http://127.0.0.1:1/v1",EG_LLM_KEY="test-only")
 with (out/"app.log").open("w") as log:
  proc=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
  try:
   for _ in range(100):
    try:get();break
    except OSError:time.sleep(.1)
   else:raise AssertionError("app failed to launch")
   with sync_playwright() as pw:
    b=pw.chromium.launch(executable_path=os.environ["EG_CHROMIUM"],headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
    page=b.new_page(viewport={"width":1440,"height":900})
    errs=[];outside=[]
    page.on("pageerror",lambda e:errs.append(str(e)))
    page.on("request",lambda req:outside.append(req.url) if req.url.startswith(("http://","https://")) and not req.url.startswith(BASE+"/") else None)
    page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card");page.locator("#import").set_input_files(str(src))
    for _ in range(100):
     assets=get()["project"]["assets"]
     if assets:break
     time.sleep(.1)
    assert len(assets)==1
    source_asset=assets[0]
    page.locator("#duration").select_option("15")
    assert page.locator("#localDesign").input_value()=="classic"
    def generate(brief):
     revision=get()["project"]["revision"];page.locator("#brief").fill(brief);page.locator("#run").click()
     for _ in range(180):
      page.wait_for_timeout(350);state=get()
      if state["project"]["revision"]!=revision and not state["running"]:break
     else:raise AssertionError(state)
     page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>0",timeout=180000)
     assert not any(e["phase"]=="failed" for e in state["events"]),state["events"]
     return state["project"]
    decorated=generate("Edit this video. Birthday video. Add balloons, stickers, animation and glow.")
    fx,overlaps=validate(decorated,portrait,True,source_asset)
    (out/"decorated.json").write_text(json.dumps(decorated,indent=2))
    print(name,"styles",Counter(c["style"] for c in fx),"overlaps",overlaps,flush=True)
    # Choose intro, outgoing and middle accent frames, avoiding exact fades.
    samples={round(decorated["fps"]*t) for t in (.45,.75,1.15,decorated["duration"]-.72)}
    for style in ("celebrate_sticker","celebrate_sparkle","celebrate_glow","celebrate_confetti"):
     picks=[c for c in fx if c["style"]==style]
     if picks:samples.add(round((picks[-1]["start"]+picks[-1]["duration"]*.48)*FPS))
    samples=sorted(k for k in samples if 0<k<round(decorated["duration"]*FPS)-1)
    d={k:capture(page,decorated,k,(W,H)) for k in samples}
    np.savez_compressed(out/"decorated-preview.npz",**{str(k):v for k,v in d.items()})
    page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
    page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=600000)
    export=data/page.locator("#resultLink").get_attribute("href").lstrip("/")
    ff("-i",export,"-f","null","-")
    probe=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames,codec_name","-of","json",str(export)]))
    v=next(s for s in probe["streams"] if s["codec_type"]=="video")
    assert (v["width"],v["height"],int(v["nb_frames"]))==((720,1280,round(decorated["duration"]*FPS)) if portrait else (1280,720,round(decorated["duration"]*FPS))),probe
    assert any(s["codec_type"]=="audio" for s in probe["streams"])
    raw=rgb_frames(export,(W,H));assert len(raw)==round(decorated["duration"]*FPS)
    original=rgb_frames(src,(W,H)); seam_checks=0
    for s in track(decorated,"Scenes")[1:]:
     cut=round(s["start"]*FPS)
     for frame in range(cut-2,cut+3):
      t=frame/FPS
      active=[c for c in track(decorated,"Media") if c["start"]-1e-7<=t<end(c)-1e-7]
      inputs=[float(np.mean(area(original[round((c["source_in"]+t-c["start"])*FPS)],(.28,.24,.72,.58)))) for c in active]
      # Don't report an intentionally dark source as a seam. If all
      # active source inputs are lit, an actual decoded black dip is a bug.
      if inputs and min(inputs)>32:
       got=float(np.mean(area(raw[frame],(.28,.24,.72,.58))))
       assert got>min(inputs)-16,(frame,got,inputs)
       seam_checks+=1
    print("decoded lit seam frames checked",seam_checks,flush=True)
    # Explicit opt-out must preserve identical source timing, transition
    # durations, and restore the old unthemed titles. Pixel comparison is
    # from actual native preview.
    baseline=generate("Edit this video. Birthday video. No effects.")
    validate(baseline,portrait,False,source_asset)
    assert signature(decorated)==signature(baseline)
    assert title(decorated)[0]["text"]=="Happy Birthday"
    assert title(decorated)[-1]["text"]=="Wishing you a beautiful year"
    # Opt-out restores the pre-theme plain title behavior, including its
    # existing short opening and closing "Happy Birthday" titles.
    assert all(c["text"]=="Happy Birthday" for c in title(baseline))
    assert abs(title(baseline)[0]["start"])<1e-7 and abs(end(title(baseline)[-1])-baseline["duration"])<1e-7
    q={k:capture(page,baseline,k,(W,H)) for k in samples}
    pixel_qa(decorated,d,q,raw,out)
    # A native clip is individually editable and its history is reversible.
    page.locator("#undo").click();page.wait_for_timeout(1100)
    restored=get()["project"];assert restored["clips"]==decorated["clips"]
    one=next(c for c in effects(restored) if c["style"]=="celebrate_balloons")
    # Clusters share one Graphics timeline lane; the visible title can
    # cover a balloon clip's hitbox. Use the native all-graphics layer
    # picker, rather than synthetic clicks through overlapping elements.
    visible_title=title(restored)[0]
    box=page.locator(f'.clip[data-id="{visible_title["id"]}"]')
    box.scroll_into_view_if_needed();r=box.bounding_box()
    page.mouse.click(r["x"]+r["width"]/2,r["y"]+r["height"]/2)
    page.locator("#graphicLayerClip").select_option(one["id"])
    page.locator("#clipColor").fill("#22ee77");page.locator("#apply").click()
    page.wait_for_timeout(750);changed=get()["project"]
    assert next(c for c in changed["clips"] if c["id"]==one["id"])["color"]=="#22ee77"
    assert signature(changed)==signature(decorated)
    page.locator("#undo").click();page.wait_for_timeout(750);assert get()["project"]["clips"]==decorated["clips"]
    generic=generate("Edit this video. Smooth transitions.")
    assert not effects(generic)
    assert not errs and not outside,(errs,outside)
    b.close()
   assert hashlib.sha256(src.read_bytes()).hexdigest()==digest
   print(name,"PASS",out,flush=True)
  finally:proc.terminate();proc.wait(timeout=10)
if __name__=="__main__":
 run("landscape",20,False);run("portrait",6,True)
 print("PASS",ROOT)
