"""Original synthetic footage -> native Highlights -> decoded moving dissolve.
No user media, no per-video timeline authoring, no network inference.
Run with EG_TEST_BINARY and EG_CHROMIUM set to actual candidate paths.
"""
import os, sys, json, tempfile, time, subprocess, pathlib, urllib.request, wave, hashlib
import numpy as np
from playwright.sync_api import sync_playwright

REPO=pathlib.Path(os.environ.get("EG_QA_REPO",pathlib.Path(__file__).resolve().parents[1]))
BIN=os.environ.get("EG_TEST_BINARY",str(REPO/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_QA_PORT","17956")); BASE=f"http://127.0.0.1:{PORT}"
ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-moving-dissolve-"))
W,H,FPS=320,180,30

def ff(*args):
 return subprocess.check_output(["ffmpeg","-v","error",*map(str,args)])
def rng_audio(duration):
 sr=48000;t=np.arange(round(sr*duration))/sr;rg=np.random.default_rng(87)
 # Nonperiodic calibration signal changes frequency each 100 ms, amplitude
 # well below limiter. First and last sample alignment can be correlated.
 freq=np.repeat(rg.choice([137,239,381,521,683,907],int(duration*10)+1),sr//10)[:len(t)]
 y=.15*np.sin(np.cumsum(freq)*2*np.pi/sr)+.025*rg.normal(size=len(t))
 y*=.75+.22*np.sin(t*1.3)
 return (y*32767).astype("<i2")
def fixture(path,duration,has_audio):
 wav=path.with_suffix(".wav");raw=path.with_suffix(".rgb")
 y,x=np.mgrid[:H,:W]
 with raw.open("wb") as f:
  for n in range(duration*FPS):
   # The scene colors and moving textured bars are source-time specific,
   # independent visual calibration probes. Dark stretch forces a gap.
   sec=n/FPS
   if duration>10 and 7<=sec<11:
    im=np.full((H,W,3),8,np.uint8)
   else:
    c=np.array([66,135,188]) if sec<8 else np.array([182,76,98])
    # A broad moving stripe, visible in the upper 2/3; repeating periods
    # deliberately unequal between channels to detect held frames.
    r=((x+n*5)%137)<44; g=((y+n*4)%103)<38
    checker=((x//19+y//16+n//8)%2)==0
    im=np.zeros((H,W,3),np.uint8)
    im[:,:,0]=np.clip(c[0]+np.where(r,48,-36)+np.where(checker,12,-12),0,255)
    im[:,:,1]=np.clip(c[1]+np.where(g,55,-40),0,255)
    im[:,:,2]=np.clip(c[2]+np.where(r^g,38,-40),0,255)
   f.write(im.tobytes())
 if has_audio:
  samples=rng_audio(duration)
  with wave.open(str(wav),"wb") as v:
   v.setparams((1,2,48000,len(samples),"NONE","not compressed")); v.writeframes(samples.tobytes())
 cmd=["-f","rawvideo","-pix_fmt","rgb24","-s",f"{W}x{H}","-r",FPS,"-i",raw]
 cmd+=["-i",wav,"-map","0:v","-map","1:a","-c:a","aac","-b:a","128k"] if has_audio else ["-an"]
 ff(*cmd,"-c:v","libx264","-crf","17","-pix_fmt","yuv420p","-threads","1","-t",duration,path)
 raw.unlink()
 return hashlib.sha256(path.read_bytes()).hexdigest()
def get():
 return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=5))
def grid(p,track):
 fps=p["fps"]
 out=[]
 for c in p["clips"]:
  if c["track"]!=track:continue
  x=dict(c)
  for key in ("start","duration","source_in"):
   v=c.get(key,0)*fps;assert abs(v-round(v))<1e-5,(key,v,c)
   x[key+"_f"]=round(v)
  out.append(x)
 return sorted(out,key=lambda c:c["start_f"])
def end(c):return c["start_f"]+c["duration_f"]
def source_end(c):return c["source_in_f"]+c["duration_f"]
def validate(p,source,has_audio,smooth,require_gap=True):
 fps=p["fps"]; total=round(p["duration"]*fps)
 scenes=grid(p,"Scenes");media=grid(p,"Media");voice=grid(p,"Voice")
 assert len(media)==len(scenes)>0 and bool(voice)==has_audio
 assert scenes[0]["start_f"]==0 and scenes[-1]["start_f"]+scenes[-1]["duration_f"]==total
 assert all(end(a)==b["start_f"] for a,b in zip(scenes,scenes[1:])),scenes
 assert all(c["asset_id"]==source["id"] and c["source_in_f"]>=0 and source_end(c)<=round(source["duration"]*fps) for c in media),media
 assert all(source_end(a)<=b["source_in_f"] for a,b in zip(media,media[1:])),media
 assert end(media[-1])==total and media[0]["start_f"]==0
 title=[c for c in p["clips"] if c.get("text") and c["track"]=="Graphics"]
 assert title and all(c["text"]=="Happy Birthday" for c in title),title
 if has_audio:
  assert len(voice)==len(media)
  for m,v in zip(media,voice):
   assert all(m[k]==v[k] for k in ("start_f","duration_f","source_in_f")), (m,v)
   assert v["volume"]>0
 fades=[]
 for i,(s,m) in enumerate(zip(scenes,media)):
  assert end(m)==end(s)
  h=s["start_f"]-m["start_f"];assert h>=0
  if i==0:assert h==0
  if i:
   prev=media[i-1];assert end(prev)==s["start_f"]
   assert h<=min(s["duration_f"]//4,scenes[i-1]["duration_f"]//4)
   if h:
    assert smooth and h>=3 and h<=round(.42*fps)
    keys=sorted((k for k in m.get("keyframes",[]) if k["property"]=="opacity"),key=lambda k:k["frame"])
    assert [(k["frame"],k["value"]) for k in keys]==[(0,0),(h,1)],keys
    if has_audio:
     assert abs(voice[i-1]["fade_out"]-h/fps)<1e-6 and abs(voice[i]["fade_in"]-h/fps)<1e-6,(voice[i-1],voice[i])
    assert media[i-1].get("effects",{}).get("layer",0)<=m.get("effects",{}).get("layer",0)
    fades.append((i,h))
   else:
    assert not [k for k in m.get("keyframes",[]) if k["property"]=="opacity"],m
  if not smooth:assert h==0
 assert sum(c["duration_f"] for c in media)-sum(h for _,h in fades)==total
 if require_gap and smooth:assert fades,(scenes,media)
 if require_gap and not smooth:assert len(media)>1
 if not require_gap:assert not fades
 return scenes,media,voice,fades

def rgb(path):
 v=ff("-i",path,"-an","-vf",f"scale={W}:{H}:flags=area","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1")
 return np.frombuffer(v,dtype=np.uint8).reshape(-1,H,W,3)
def audio(path,rate):
 return np.frombuffer(ff("-i",path,"-map","0:a:0","-ac",1,"-ar",rate,"-f","s16le","pipe:1"),dtype="<i2").astype(np.float64)/32768
def ease(x,curve):
 def cubic(a,b,t):return 3*(1-t)**2*t*a+3*(1-t)*t*t*b+t**3
 lo,hi=0.,1.
 for _ in range(32):
  m=(hi+lo)/2
  if cubic(curve[0],curve[2],m)<x:lo=m
  else:hi=m
 return cubic(curve[1],curve[3],(lo+hi)/2)

def decoded_check(original,path,p,scenes,media,voice,fades,data):
 src,render=rgb(original),rgb(path); total=round(p["duration"]*p["fps"])
 assert len(render)==total
 probe=json.loads(ffprobe(path))
 assert (probe["streams"][0]["width"],probe["streams"][0]["height"],int(probe["streams"][0]["nb_frames"]))==(1280,720,total)
 roi=(slice(15,105),slice(10,310))
 checks=[]
 for i,h in fades:
  prev,m=media[i-1],media[i]
  k0=m["start_f"]; k1=k0+h; curve=next(k["curve"] for k in m["keyframes"] if k["property"]=="opacity" and k["frame"]==0)
  def actual(c,k,j=0):
   q=c["source_in_f"]+k-c["start_f"]+j
   return src[max(0,min(len(src)-1,q))][roi].astype(np.float32)
  def error(a,b):return float(np.mean(np.abs(a-b)))
  for k,c in [(k0-1,prev),(k1,m)]:
   output=render[k][roi].astype(np.float32);delta=min(error(output,actual(c,k,d)) for d in (-1,0,1))
   assert delta<12,(k,delta)
  # Distinct pixel probe at three exact positions: compare calibrated
  # decoded source time mapping, including a one-source-frame seek tolerance.
  errors=[];out_hold_errors=[];in_hold_errors=[]
  for k in range(k0+2,k1-1):
   alpha=ease((k-k0)/h,curve)
   if not .18<alpha<.82:continue
   output=render[k][roi].astype(np.float32)
   moving=min(error(output,(1-alpha)*actual(prev,k,a)+alpha*actual(m,k,b)) for a in (-1,0,1) for b in (-1,0,1))
   out_hold=min(error(output,(1-alpha)*actual(prev,held,a)+alpha*actual(m,k,b)) for held in (k0,k1-1) for a in (-1,0,1) for b in (-1,0,1))
   in_hold=min(error(output,(1-alpha)*actual(prev,k,a)+alpha*actual(m,held,b)) for held in (k0,k1) for a in (-1,0,1) for b in (-1,0,1))
   errors.append(moving);out_hold_errors.append(out_hold);in_hold_errors.append(in_hold)
  assert errors and np.mean(errors)<12,errors
  # Not simply frozen boundary images: moving-source prediction must beat
  # either held-source endpoint hypothesis over overlap interiors.
  # A deliberately black span may be selected at a real outgoing edge:
  # if the original source itself did not move, a hold is indistinguishable.
  out_moves=error(actual(prev,k0),actual(prev,k1-1))>4
  in_moves=error(actual(m,k0),actual(m,k1))>4
  if out_moves:assert np.mean(out_hold_errors)>np.mean(errors)+1.0,(errors,out_hold_errors)
  if in_moves: assert np.mean(in_hold_errors)>np.mean(errors)+1.0,(errors,in_hold_errors)
  checks.append(dict(cut=k1,overlap=h,moving_mae=float(np.mean(errors)),held_outgoing_mae=float(np.mean(out_hold_errors)),held_incoming_mae=float(np.mean(in_hold_errors)),outgoing_source_moves=out_moves,incoming_source_moves=in_moves))
 assert any(c["outgoing_source_moves"] and c["incoming_source_moves"] for c in checks),checks
 # Compare output sound samples against the exact authored triangular envelopes.
 sr=48000; assets={a["id"]:a for a in p["assets"]}
 asset=assets[voice[0]["asset_id"]]
 assert asset["url"].endswith("-original.wav")
 wav=data/asset["url"].removeprefix("/")
 raw=audio(wav,sr); orig=audio(original,sr)
 common=min(len(raw),len(orig));assert np.corrcoef(raw[:common],orig[:common])[0,1]>.95
 out=audio(path,sr); expected=np.zeros(round(p["duration"]*sr))
 for c in voice:
  n=round(c["duration"]*sr); x=round(c["source_in"]*sr); st=round(c["start"]*1000)*sr//1000
  t=np.arange(n)/sr;gain=np.full(n,c["volume"],np.float64)
  if c.get("fade_in",0):gain*=np.minimum(1,t/c["fade_in"])
  if c.get("fade_out",0):gain*=np.maximum(0,np.minimum(1,(c["duration"]-t)/c["fade_out"]))
  n=min(n,len(raw)-x,len(expected)-st);expected[st:st+n]+=raw[x:x+n]*gain[:n]
 assert np.max(np.abs(out))<.95 and np.max(np.abs(expected))<.95
 for i,h in fades:
  begin=round(media[i]["start"]*sr);n=round(h/p["fps"]*sr);ref=expected[begin:begin+n];ref=ref-ref.mean()
  corr=[]
  for lag in range(-48,49):
   q=out[begin+lag:begin+lag+n];q=q-q.mean()
   corr.append((float(np.dot(ref,q)/(np.linalg.norm(ref)*np.linalg.norm(q)+1e-10)),lag,float(np.linalg.norm(ref-q)/(np.linalg.norm(ref)+1e-10))))
  best=max(corr);assert best[0]>.80 and best[2]<.65,best
  checks[next(j for j,c in enumerate(checks) if c["cut"]==scenes[i]["start_f"])].update(audio_correlation=best[0],audio_lag_48k=best[1],audio_normalized_error=best[2])
 print("DECODED NATIVE MOVING DISSOLVE + AUDIO",json.dumps(checks),flush=True)
 return checks

def ffprobe(path):
 return subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames,codec_name","-of","json",str(path)])

def run(name,duration,sound,export=False):
 root=ROOT/name;root.mkdir();data=root/"data";src=root/"fixture.mp4";digest=fixture(src,duration,sound)
 env=dict(os.environ)
 for key in list(env):
  if key.startswith("EG_ACTION_"):env.pop(key)
 env.update(EG_DATA=str(data),EG_PORT=str(PORT),EG_LLM_URL="http://127.0.0.1:1/v1",EG_LLM_KEY="never-use-test",EG_OPEN_BROWSER="0")
 with (root/"app.log").open("w") as log:
  proc=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
  try:
   for _ in range(100):
    try:get();break
    except OSError:time.sleep(.1)
   else:raise AssertionError("service unavailable")
   with sync_playwright() as pw:
    b=pw.chromium.launch(executable_path=os.environ["EG_CHROMIUM"],headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
    page=b.new_page(viewport={"width":1440,"height":900});errors=[];outside=[]
    page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http://","https://")) and not r.url.startswith(BASE+"/") else None)
    page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
    page.locator("#import").set_input_files(str(src));page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===1",timeout=20000)
    for _ in range(100):
     before=get()["project"]
     if before["assets"]:break
     time.sleep(.1)
    source=before["assets"][0]
    assert page.locator("#localDesign").input_value()=="classic"
    page.locator("#duration").select_option("15")
    def generate(brief):
     page.locator("#brief").fill(brief);page.locator("#run").click()
     page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>0",timeout=180000)
     st=get();assert not st["running"] and not any(e["phase"]=="failed" for e in st["events"]),st["events"]
     return st["project"]
    smooth=generate("Edit this video. Birthday video. Smooth transitions. No decorative effects.")
    scenes,media,voice,fades=validate(smooth,source,sound,True,duration>15)
    (root/"smooth.json").write_text(json.dumps(smooth,indent=2))
    if export:
     page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
     page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=600000)
     rendered=data/page.locator("#resultLink").get_attribute("href").lstrip("/")
     ff("-i",rendered,"-f","null","-")
     checks=decoded_check(src,rendered,smooth,scenes,media,voice,fades,data)
     (root/"checks.json").write_text(json.dumps(checks,indent=2))
    if duration>15:
     hard=generate("Edit this video. Birthday video. Hard cuts, no transitions. No decorative effects.")
     (root/"hard.json").write_text(json.dumps(hard,indent=2))
     hs,hm,hv,hf=validate(hard,source,sound,False,True)
     assert not hf
     def title(p):return [(c["text"],c["start"],c["duration"]) for c in p["clips"] if c["track"]=="Graphics"]
     assert title(hard)==title(smooth)
     page.locator("#undo").click();page.wait_for_timeout(1200)
     undo=get()["project"];assert undo["clips"]==smooth["clips"],"Undo failed to restore editable smooth clip timeline"
    assert not errors and not outside,(errors,outside)
    b.close()
   assert hashlib.sha256(src.read_bytes()).hexdigest()==digest
   print(name,"scenes",len(scenes),"fades",fades,"sound",sound,"frames",round(smooth["duration"]*FPS),"PASS",flush=True)
  finally:proc.terminate();proc.wait(timeout=10)

if __name__=="__main__":
 run("moving-sound",20,True,True)
 run("no-handle-silent",4,False)
 print("PASS",ROOT)
