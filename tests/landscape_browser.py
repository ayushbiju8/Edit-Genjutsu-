"""Synthetic native 16:9 footage: browser preview/UI export, headless CLI and decoded geometry."""
import base64,io,json,os,pathlib,subprocess,tempfile,time,urllib.request
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ["EG_TEST_BINARY"]
PORT=int(os.environ.get("EG_TEST_PORT","17942"))
BASE=f"http://127.0.0.1:{PORT}"
COLORS=[(204,58,80),(68,175,110),(45,112,219),(228,184,50)]
def req(path):
 with urllib.request.urlopen(BASE+path,timeout=4) as r:return json.load(r)
def verify(im,tol=12):
 for (x,y),want in zip([(0.03,.04),(.97,.04),(.03,.96),(.97,.96)],COLORS):
  have=im.getpixel((int(x*im.width),int(y*im.height)))
  assert max(abs(a-b) for a,b in zip(have,want))<=tol,(have,want,x,y)
 mask=[(x,y) for y in range(im.height//3,im.height*2//3) for x in range(im.width//3,im.width*2//3) if min(im.getpixel((x,y)))>226]
 width=max(x for x,y in mask)-min(x for x,y in mask)+1
 height=max(y for x,y in mask)-min(y for x,y in mask)+1
 assert .90<width/height<1.10,(width,height)
with tempfile.TemporaryDirectory(prefix="eg-native-landscape-") as t:
 root=pathlib.Path(t);data=root/"data";data.mkdir()
 src=Image.new("RGB",(640,360));d=ImageDraw.Draw(src)
 for j,color in enumerate(COLORS):
  x=(j%2)*320;y=(j//2)*180;d.rectangle((x,y,x+319,y+179),fill=color)
 d.ellipse((285,145,354,214),fill="white")
 src.save(root/"still.png")
 file=root/"landscape.webm"
 subprocess.run(["ffmpeg","-v","error","-loop","1","-i",str(root/"still.png"),"-t","2","-r","24","-c:v","libvpx-vp9","-pix_fmt","yuv420p","-threads","1",str(file)],check=True)
 (data/"project.json").write_text(json.dumps(dict(revision=7,title="Wide footage",duration=2,fps=24,width=1920,height=1080,brief="",assets=[],clips=[])))
 app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
 try:
  for i in range(100):
   try:token=req("/api/session")["token"];break
   except OSError:time.sleep(.05)
  else:raise AssertionError("service not ready")
  pid=req("/api/state")["project_id"]
  assert req("/api/state")["project"]["width"]==1920
  def edit(command):
   obj={"revision":req("/api/state")["project"]["revision"],"command":command}
   r=urllib.request.Request(BASE+"/api/edit",json.dumps(obj).encode(),{"Content-Type":"application/json","X-EG-Token":token,"X-EG-Project":pid})
   return urllib.request.urlopen(r,timeout=10)
  def decode(file,n,expected):
   info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(file)]))["streams"][0]
   assert (info["width"],info["height"],int(info["nb_frames"]))==(*expected,48),info
   frame=subprocess.check_output(["ffmpeg","-v","error","-i",str(file),"-vf",f"select=eq(n\\,{n})","-frames:v","1","-threads","1","-f","image2pipe","-vcodec","png","-"])
   return Image.open(io.BytesIO(frame)).convert("RGB")
  with sync_playwright() as p:
   opts={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage"]}
   if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
   b=p.chromium.launch(**opts);page=b.new_page(viewport={"width":1440,"height":900});errors=[]
   page.on("pageerror",lambda e:errors.append(str(e)));page.goto(BASE)
   page.locator("#import").set_input_files(str(file))
   page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length>1",timeout=15000)
   for _ in range(100):
    assets=req("/api/state")["project"]["assets"]
    if assets:break
    time.sleep(.1)
   else:raise AssertionError(page.locator("#toast").inner_text())
   a=assets[0]
   for i,mode in enumerate(["clean","cinema"]):
    with edit({"op":"add","clip":{"id":mode,"track":"Scenes","start":i,"duration":1,"text":"WIDE TITLE","presentation":mode,"style":"ink","layout":"editorial","motion":"none"}}):pass
   with edit({"op":"add","clip":{"id":"footage","track":"Media","start":0,"duration":2,"asset_id":a["id"],"style":"media","motion":"none","effects":{"fit":"cover"}}}):pass
   page.wait_for_function("document.querySelectorAll('.clip').length===3")
   def frame(n):
    page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",n/24)
    page.wait_for_timeout(550)
    x=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
    im=Image.open(io.BytesIO(x)).convert("RGB")
    assert im.width/im.height==16/9
    return im
   clean=frame(12);verify(clean)
   cinema=frame(36);assert sum(1 for y in range(int(.54*cinema.height),int(.84*cinema.height)) for x in range(cinema.width) if min(cinema.getpixel((x,y)))>225)>50
   assert page.locator(".preview-landscape").count()==1
   page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
   page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=180000)
   export=data/page.locator("#resultLink").get_attribute("href").lstrip("/")
   verify(decode(export,12,(1280,720)))
   assert not errors,errors;b.close()
  output=root/"headless.mp4"
  cmd=["python3",str(ROOT/"scripts/headless-export.py"),"--connect-port",str(PORT),"--quality","1080p","--output",str(output),"--timeout","180","--chromium-arg=--no-sandbox"]
  if os.environ.get("EG_CHROMIUM"):cmd+=["--chromium",os.environ["EG_CHROMIUM"]]
  subprocess.run(cmd,check=True,timeout=200)
  verify(decode(output,12,(1920,1080)))
  print("PASS 16:9 visible canvas; native Clean full-bleed source and unstretched marker; Cinema title; decoded 1280x720 browser and 1920x1080 headless, 48 frames each")
 finally:app.terminate();app.wait(timeout=10)
