"""Actual preview/export transition parity on independently moving source media.
No external service, music, or borrowed footage; exact baseline frame samples.
"""
import base64,io,json,os,pathlib,subprocess,tempfile,time,urllib.request,uuid
from PIL import Image,ImageChops,ImageStat,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ["EG_TEST_BINARY"];PORT=os.environ.get("EG_TEST_PORT","17985");BASE=f"http://127.0.0.1:{PORT}"
def encode(path,color,flip):
 frames=[]
 for n in range(30):
  im=Image.new("RGB",(180,320),color)
  d=ImageDraw.Draw(im);x=(10+4*n) if not flip else (130-4*n);d.rectangle((x,100,x+21,130),fill=(245,245,245))
  # asymmetric horizontal bar proves true vertical push rather than fade.
  d.rectangle((0,220,179,247),fill=(25,190,75) if not flip else (225,180,35));frames.append(im.tobytes())
 subprocess.run(["ffmpeg","-v","error","-f","rawvideo","-pix_fmt","rgb24","-s","180x320","-r","30","-i","-","-c:v","libvpx","-b:v","0","-crf","8","-threads","1","-pix_fmt","yuv420p","-an",str(path)],input=b"".join(frames),check=True)
def mae(a,b):return sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)/3
def expected(before,after,kind,q):
 w,h=before.size;q=q*q*(3-2*q);im=before.copy()
 if kind=="push_up":
  dy=int(h*q+.5)
  if dy<h:im.paste(before.crop((0,dy,w,h)),(0,0))
  if dy:im.paste(after.crop((0,0,w,dy)),(0,h-dy))
 else:
  dx=int(w*q+.5);left=w-dx if kind=="wipe_left" else (w-dx)//2
  if dx:im.paste(after.crop((left,0,left+dx,h)),(left,0))
 return im
with tempfile.TemporaryDirectory(prefix="eg-composite-transitions-") as tmp:
 root=pathlib.Path(tmp);red=root/"red.webm";blue=root/"blue.webm"
 encode(red,(210,30,35),False);encode(blue,(24,45,210),True)
 app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(root/"data"),EG_PORT=PORT),stdout=subprocess.DEVNULL)
 token=""
 def req(path,body=None):
  headers={} if body is None else {"X-EG-Token":token,"Content-Type":"application/json"}
  return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,None if body is None else json.dumps(body).encode(),headers),timeout=30))
 def state():return req("/api/state")["project"]
 def edit(c):return req("/api/edit",dict(revision=state()["revision"],command=c))
 try:
  for _ in range(100):
   try:token=req("/api/session")["token"];break
   except OSError:time.sleep(.1)
  else:raise AssertionError("server startup failed")
  with sync_playwright() as pw:
   b=pw.chromium.launch(headless=True,executable_path=os.environ.get("EG_CHROMIUM","/tmp/chromium"),args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
   page=b.new_page(viewport={"width":1440,"height":900});errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
   page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card");page.locator("#import").set_input_files([str(red),str(blue)])
   page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===2",timeout=20000)
   assets={a["name"]:a["id"] for a in state()["assets"]};assert set(assets)=={"red.webm","blue.webm"},assets
   edit(dict(op="reset",title="Moving transition test",duration=2,brief="Original synthetic markers"))
   ids=[]
   for start,source in [(0,"red.webm"),(1,"blue.webm")]:
    sid=uuid.uuid4().hex;ids.append(sid)
    edit(dict(op="add",clip=dict(id=sid,track="Scenes",start=start,duration=1,text="Test",presentation="clean",style="ink",motion="none")))
    edit(dict(op="add",clip=dict(id=uuid.uuid4().hex,track="Media",start=start,duration=1,text="",style="media",motion="none",asset_id=assets[source])))
   page.wait_for_function("document.querySelectorAll('.clip').length===4")
   def canvas():
    raw=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1]);return Image.open(io.BytesIO(raw)).convert("RGB")
   def marker_ok(im,f):
    # Known physical marker centers in the original moving video. White stripe
    # must be at the exact intended source frame; the rest remains saturated.
    n=f%30;w,h=im.size;center=(10+4*n if f<30 else 130-4*n)+10.5
    y=round(115*h/320);row=im.load();xs=[x for x in range(w) if min(row[x,y])>200]
    return bool(xs) and abs(sum(xs)/len(xs)-center*w/180)<3.5
   def seek(f,predicate):
    page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",f/30)
    limit=time.monotonic()+7
    while time.monotonic()<limit:
     page.wait_for_timeout(130);im=canvas()
     if predicate(im):return im
    raise AssertionError(f"preview frame {f} failed expected decoded pixel condition")
   frames=[24,25,27,29,30,31,33,35,36]
   base={f:seek(f,lambda im,f=f:marker_ok(im,f)) for f in frames}
   page.locator(f'.clip[data-id="{ids[1]}"]').click();page.locator("#sceneTransition summary").click()
   matches={}
   for kind in ["wipe_left","push_up","split_reveal"]:
    page.locator("#transitionKind").select_option(kind);page.locator("#transitionFrames").fill("6");page.locator("#apply").click()
    page.wait_for_function("document.querySelector('#transitionHint').textContent.includes('12 frames total')")
    assert next(c for c in state()["clips"] if c["id"]==ids[1])["transition"]==dict(kind=kind,frames=6)
    exp={}
    for f in frames:
     if abs(f-30)>=6:target=base[f]
     else:target=expected(base[f] if f<30 else base[29],base[30] if f<30 else base[f],kind,(f-24)/12)
     exp[f]=target
     actual=seek(f,lambda im,target=target:mae(im,target)<1.2)
     matches[kind,f]=mae(actual,target)
    # Backward seek ensures no stale opposite-boundary buffer.
    seek(27,lambda im:mae(im,exp[27])<1.2)
   print("PASS all three actual UI modes, moving-source preview exact geometry, backward seek",max(matches.values()),flush=True)
   page.locator("#undo").click();page.wait_for_function("document.querySelector('#transitionKind').value==='push_up'")
   page.locator("#redo").click();page.wait_for_function("document.querySelector('#transitionKind').value==='split_reveal'")
   seek(30,lambda im:mae(im,exp[30])<1.2)
   page.locator("#exportQuality").select_option("720p");page.locator("#export").click();page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=180000)
   movie=root/"result.mp4";movie.write_bytes(urllib.request.urlopen(BASE+page.locator("#resultLink").get_attribute("href"),timeout=30).read())
   info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(movie)]))["streams"][0]
   assert (info["width"],info["height"],int(info["nb_frames"]))==(720,1280,60),info
   raw=subprocess.check_output(["ffmpeg","-v","error","-i",str(movie),"-vf","scale=270:480:flags=bilinear","-f","rawvideo","-pix_fmt","rgb24","-threads","1","-"]);size=270*480*3;assert len(raw)==size*60
   errors_px={}
   for f in frames:
    actual=Image.frombytes("RGB",(270,480),raw[f*size:(f+1)*size]);target=exp[f].resize(actual.size,Image.Resampling.BILINEAR)
    errors_px[f]=mae(actual,target);assert errors_px[f]<5,(f,errors_px[f])
   assert not errors,errors
   if os.environ.get("EG_TEST_OUTPUT"):
    dest=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);dest.mkdir(parents=True,exist_ok=True)
    (dest/"composite-split.mp4").write_bytes(movie.read_bytes())
   print("PASS MP4 60 decoded frames, preview/export source composition parity, max sampled mean RGB difference",max(errors_px.values()),flush=True)
   b.close()
 finally:app.terminate();app.wait(timeout=10)
