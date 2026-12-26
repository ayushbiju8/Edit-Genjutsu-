"""Real UI keyframe/curve/trim regression and five-second rendered sample.
Requires Playwright Python, Pillow, Chromium, ffmpeg and built debug binary.
"""
import base64,json,os,pathlib,subprocess,tempfile,time,urllib.request,shutil
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=17882;BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-keyframes-") as tmp:
 tmp=pathlib.Path(tmp);app=subprocess.Popen([str(ROOT/"target/debug/edit-genjutsu")],env=dict(os.environ,EG_DATA=str(tmp/"data"),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
 try:
  for _ in range(60):
   try:session=json.load(urllib.request.urlopen(BASE+"/api/session",timeout=1));break
   except OSError:time.sleep(.1)
  def state():return json.load(urllib.request.urlopen(BASE+"/api/state"))
  def post(path,body):
   req=urllib.request.Request(BASE+path,json.dumps(body).encode(),{"Content-Type":"application/json","X-EG-Token":session["token"]})
   return json.load(urllib.request.urlopen(req))
  im=Image.new("RGB",(900,680),"#e3bc73")
  d=ImageDraw.Draw(im);d.rounded_rectangle((180,100,720,580),radius=40,fill="#583271");d.ellipse((300,210,600,510),fill="#bbef58")
  image=tmp/"shape.png";im.save(image)
  with sync_playwright() as pw:
   args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
   if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
   opt={"headless":True,"args":args}
   if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
   b=pw.chromium.launch(**opt);page=b.new_page(viewport={"width":1440,"height":900})
   errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
   page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
   page.locator("#import").set_input_files(str(image))
   page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length === 1",timeout=15000)
   post("/api/generate",{"brief":"Motion test. Shift the artwork. Keep the result.","duration":5,"provider":"local"})
   for _ in range(200):
    if not state()["running"]:break
    time.sleep(.1)
   page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.key-dot').length >= 2",timeout=30000)
   snap=state();graphics=[c for c in snap["project"]["clips"] if c["track"]=="Graphics"]
   assert graphics and all(len(c["keyframes"])==6 for c in graphics)
   assert any(e["worker"]=="Motion" and "keyframes" in e["message"] for e in snap["events"])
   clip=next(c for c in snap["project"]["clips"] if c["track"]=="Media")
   id=clip["id"]
   # use deterministic imported imagery; keep existing media transform while making motion fully keyed
   page.locator(f'.clip[data-id="{id}"]').click()
   page.locator("#clipMotion").select_option("none");page.locator("#apply").click()
   page.wait_for_function("document.querySelector('#clipMotion').value === 'none'")
   def get_clip():return next(c for c in state()["project"]["clips"] if c["id"]==id)
   def wait_key(n,prop="x"):
    for _ in range(50):
     ks=[k for k in get_clip()["keyframes"] if k["property"]==prop]
     if len(ks)==n:return ks
     time.sleep(.1)
    raise AssertionError(get_clip())
   page.locator("#kfProperty").select_option("x")
   page.locator("#kfFrame").fill("0");page.locator("#kfFrame").press("Tab")
   page.locator("#kfValue").fill("-240");page.locator("#kfEasing").select_option("ease_out")
   page.locator("#kfSet").click();wait_key(1)
   page.locator("#kfFrame").fill("30");page.locator("#kfFrame").press("Tab")
   page.locator("#kfValue").fill("240");page.locator("#kfSet").click();ks=wait_key(2)
   assert sorted(k["frame"] for k in ks)==[0,30] and sorted(k["value"] for k in ks)==[-240,240],ks
   page.locator("#kfPrev").click()
   page.wait_for_function("document.querySelector('#kfFrame').value === '0'")
   # Drag the live outgoing curve handle; check the persisted keyframe was modified.
   old=next(k["curve"] for k in get_clip()["keyframes"] if k["property"]=="x" and k["frame"]==0)
   h=page.locator("#curveH1");h.scroll_into_view_if_needed();r=h.bounding_box()
   page.mouse.move(r["x"]+r["width"]/2,r["y"]+r["height"]/2);page.mouse.down();page.mouse.move(r["x"]+r["width"]/2+12,r["y"]+r["height"]/2+8,steps=5);page.mouse.up()
   for _ in range(30):
    new=next(k["curve"] for k in get_clip()["keyframes"] if k["property"]=="x" and k["frame"]==0)
    if new!=old:break
    time.sleep(.15)
   assert new!=old,(old,new)
   page.locator("#kfNext").click()
   page.wait_for_function("document.querySelector('#kfFrame').value === '30'")
   page.locator("#frameNext").click();assert page.locator("#timecode").text_content()=="00:01:01"
   page.locator("#framePrev").click();assert page.locator("#timecode").text_content()=="00:01:00"
   # Preview resolution changes without altering the project or final export.
   before_revision=state()["project"]["revision"]
   for quality,w,h in [("270",270,480),("810",810,1440),("540",540,960)]:
    page.locator("#previewQuality").select_option(quality)
    page.wait_for_function(f"document.querySelector('#canvas').width === {w} && document.querySelector('#canvas').height === {h}")
   assert state()["project"]["revision"]==before_revision
   # The asset moves across the same preview canvas; compare two frames.
   def save_canvas(frame,path):
    page.locator("#kfFrame").fill(str(frame));page.locator("#kfFrame").press("Tab");page.wait_for_timeout(350)
    png=page.locator("#canvas").evaluate("canvas=>canvas.toDataURL('image/png')")
    path.write_bytes(base64.b64decode(png.split(",")[1]))
   save_canvas(0,tmp/"frame0.png");save_canvas(30,tmp/"frame30.png")
   def lime_centroid(path):
    pic=Image.open(path).convert("RGB");coords=[x for y in range(390,670) for x in range(pic.width) if (lambda c: c[1]>205 and 140<c[0]<220 and c[2]<135)(pic.getpixel((x,y)))]
    assert coords,"missing imported image"
    return sum(coords)/len(coords)
   x0=lime_centroid(tmp/"frame0.png");x1=lime_centroid(tmp/"frame30.png")
   assert x1-x0>100,(x0,x1)
   page.screenshot(path=str(tmp/"keyframes.png"))
   # Real trim action using the right handle; preserve the source keyframes within the new clip.
   before=get_clip();h=page.locator(f'.clip[data-id="{id}"] .trim-edge.right');h.scroll_into_view_if_needed();r=h.bounding_box()
   page.mouse.move(r["x"]+2,r["y"]+r["height"]/2);page.mouse.down();page.mouse.move(r["x"]-25,r["y"]+r["height"]/2,steps=6);page.mouse.up()
   for _ in range(30):
    after=get_clip()
    if after["duration"]<before["duration"]-.01:break
    time.sleep(.15)
   assert after["duration"]<before["duration"],(before,after)
   assert all(k["frame"]<=round(after["duration"]*30) for k in after["keyframes"])
   page.locator("#undo").click()
   page.wait_for_function("!document.querySelector('#undo').disabled")
   for _ in range(30):
    if abs(get_clip()["duration"]-before["duration"])<1e-5:break
    time.sleep(.1)
   assert abs(get_clip()["duration"]-before["duration"])<1e-5
   # Cancel while streaming a lower-quality export. The next export must still work.
   page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
   page.wait_for_function("document.querySelector('#renderProgress').value >= 2",timeout=30000)
   scratch=tmp/"data"/"frames"
   assert len(list(scratch.rglob("*.jpg")))==0,"streaming must not stage JPEGs"
   page.locator("#cancelExport").click()
   page.wait_for_function("!document.querySelector('#export').disabled && document.querySelector('#exportProgress').textContent === 'Export cancelled'",timeout=30000)
   assert not list(scratch.iterdir()) and not list((tmp/"data"/"exports").iterdir())
   page.locator("#exportQuality").select_option("1080p")
   start=time.monotonic();page.locator("#export").click();page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=300000)
   url=page.locator("#resultLink").get_attribute("href");assert url and url.endswith(".mp4")
   video=tmp/"data"/url.lstrip("/")
   meta=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(video)]))
   v=meta["streams"][0];assert(v["width"],v["height"],int(v["nb_frames"]))==(1080,1920,150)
   subprocess.run(["ffmpeg","-v","error","-i",str(video),"-f","null","-"],check=True)
   # Full-resolution export: verify the same relative movement, not just header metadata.
   for f,t in [("e0.png","0"),("e1.png","1")]:
    subprocess.run(["ffmpeg","-v","error","-ss",t,"-i",str(video),"-vf","scale=540:960","-frames:v","1","-threads","1",str(tmp/f)],check=True)
   ex0=lime_centroid(tmp/"e0.png");ex1=lime_centroid(tmp/"e1.png")
   assert ex1-ex0>100 and abs((ex1-ex0)-(x1-x0))<12,(ex0,ex1,x0,x1)
   assert not list(scratch.iterdir()),"temporary output not cleaned"
   assert not errors,errors
   print(f"PASS: worker keys, key UI, draggable curve, frame step, trim+undo, preview resolution, cancel/restart, no staged JPEGs, preview/export motion {x1-x0:.1f}/{ex1-ex0:.1f}px; 150 frames, {time.monotonic()-start:.1f}s export, no JS errors",flush=True)
   if os.environ.get("EG_TEST_OUTPUT"):
    out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True)
    for f in [tmp/"keyframes.png",tmp/"frame0.png",tmp/"frame30.png",tmp/"e0.png",tmp/"e1.png",video]:shutil.copy2(f,out/f.name)
   b.close()
 finally:
  app.terminate();app.wait(timeout=10)
