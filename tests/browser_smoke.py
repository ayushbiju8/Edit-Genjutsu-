"""Full local UI, media, worker-events and rendered MP4 smoke test.
Requires Playwright Python, Pillow, ffmpeg, ffprobe, prebuilt debug binary and Chromium.
Set EG_CHROMIUM to an installed Chromium executable; optional EG_TEST_OUTPUT for evidence.
"""
import json, os, pathlib, subprocess, tempfile, time, urllib.request, shutil
from PIL import Image, ImageDraw
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=17879
BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-browser-") as tmp:
 tmp=pathlib.Path(tmp)
 env=dict(os.environ,EG_DATA=str(tmp/"data"),EG_PORT=str(PORT))
 app=subprocess.Popen([os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))],env=env,stdout=subprocess.DEVNULL)
 try:
  for _ in range(50):
   try:urllib.request.urlopen(BASE+"/api/session",timeout=1).close();break
   except OSError:time.sleep(.1)
  im=Image.new("RGB",(900,680),"#e3bc73")
  d=ImageDraw.Draw(im)
  for i in range(0,900,25):d.line((i,0,900-i,680),fill="#d5a85e",width=3)
  d.rounded_rectangle((180,100,720,580),radius=40,fill="#583271")
  d.ellipse((300,210,600,510),fill="#bbef58")
  image=tmp/"shape.png";im.save(image)
  tone=tmp/"test-tone.wav"
  subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","sine=frequency=440:duration=30","-af","volume=0.05",str(tone)],check=True)
  def state():return json.load(urllib.request.urlopen(BASE+"/api/state"))
  with sync_playwright() as pw:
   args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
   if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
   opt={"headless":True,"args":args}
   if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
   b=pw.chromium.launch(**opt);page=b.new_page(viewport={"width":1440,"height":900})
   errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
   page.goto(BASE)
   page.wait_for_selector("#assetGrid .asset-card")
   page.locator("#import").set_input_files([str(image),str(tone)])
   page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length === 2",timeout=15000)
   page.locator("#brief").fill("Small ideas grow. Curiosity makes change. Build the future. Make creativity simple. A better story begins here.")
   page.locator("#duration").select_option("30")
   page.locator("#run").click()
   page.wait_for_selector(".clip",timeout=30000)
   page.wait_for_timeout(1300);page.screenshot(path=str(tmp/"working.png"))
   page.wait_for_function("!document.querySelector('#run').disabled",timeout=30000)
   snap=state();assert len(snap["project"]["clips"])>=20
   assert len({e["worker"] for e in snap["events"]})>=9
   assert not any(e["phase"]=="failed" for e in snap["events"])
   page.locator("#scrub").evaluate("el => {el.value = 4.3; el.dispatchEvent(new Event('input'))}")
   page.wait_for_timeout(400);page.screenshot(path=str(tmp/"complete.png"))
   page.locator(".clip").first.click();page.locator("#clipText").fill("Ideas grow");page.locator("#apply").click()
   page.wait_for_timeout(500);assert any(c["text"]=="Ideas grow" for c in state()["project"]["clips"])
   page.locator("#undo").click();page.wait_for_timeout(500)
   assert not any(c["text"]=="Ideas grow" for c in state()["project"]["clips"])
   start=time.monotonic();page.locator("#export").click()
   page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=600000)
   url=page.locator("#resultLink").get_attribute("href")
   assert url and url.endswith(".mp4"),page.locator("#exportProgress").text_content()
   assert not errors,errors
   video=tmp/"data"/url.lstrip("/")
   meta=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,codec_name,width,height,nb_frames,duration","-of","json",str(video)]))
   v=next(s for s in meta["streams"] if s["codec_type"]=="video")
   a=next(s for s in meta["streams"] if s["codec_type"]=="audio")
   assert (v["width"],v["height"],int(v["nb_frames"]))==(1080,1920,900),meta
   assert v["codec_name"]=="h264" and a["codec_name"]=="aac"
   subprocess.run(["ffmpeg","-v","error","-i",str(video),"-f","null","-"],check=True)
   # Check imported image is actually present inside the exported frame (regression for stale Canvas clipping).
   frame=tmp/"rendered.png";subprocess.run(["ffmpeg","-v","error","-ss","1.5","-i",str(video),"-frames:v","1","-threads","1",str(frame)],check=True)
   rendered=Image.open(frame).convert("RGB")
   pixel=rendered.getpixel((540,1060))
   background=rendered.getpixel((400,920))
   assert pixel[1]>160 and pixel[0]>100 and pixel[2]<155,("export missing lime fixture",pixel)
   assert background[2]>background[1]+25 and background[0]<150,("export missing purple fixture",background)
   page.screenshot(path=str(tmp/"export.png"))
   print("PASS: generated",len(snap["project"]["clips"]),"clips,",len(snap["events"]),"events, 900 frames + AAC; browser errors:",errors,"export seconds:",round(time.monotonic()-start,2),flush=True)
   if os.environ.get("EG_TEST_OUTPUT"):
    out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True)
    for f in [tmp/"working.png",tmp/"complete.png",tmp/"export.png",video,frame]:shutil.copy2(f,out/f.name)
   b.close()
 finally:
  app.terminate();app.wait(timeout=10)
