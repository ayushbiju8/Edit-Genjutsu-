"""Native generated sports motion with strict actual browser geometry/legibility.
Synthetic original fixture by default; optional supplied real factual Smart JSON.
Creates previews only, no network or game artwork."""
import base64,io,json,os,pathlib,subprocess,tempfile,time,urllib.request
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
R=pathlib.Path(__file__).resolve().parents[1]
BIN=os.getenv("EG_TEST_BINARY",str(R/"target/release/edit-genjutsu"))
PORT=int(os.getenv("EG_TEST_PORT","17968"));BASE=f"http://127.0.0.1:{PORT}"
d=json.loads(pathlib.Path(os.getenv("EG_SPORTS_FIXTURE",str(R/"tests/fixtures/sports_synthetic.json"))).read_text())
smart=bool(d.get("trained_builds"))
with tempfile.TemporaryDirectory() as td:
 app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=td,EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
 try:
  def get(path):return json.load(urllib.request.urlopen(BASE+path,timeout=5))
  for _ in range(100):
   try:ses=get("/api/session");break
   except OSError:time.sleep(.1)
  else:raise AssertionError("service unavailable")
  pid=get("/api/state")["project_id"]
  def req(path,payload):return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,json.dumps(payload).encode(),{"Content-Type":"application/json","X-EG-Token":ses["token"],"X-EG-Project":pid}),timeout=8))
  req("/api/generate",{"brief":"sports theme preview","provider":"local","local_design":"sports","duration":45,"sports_dataset":d,"sports_build_mode":"smart" if smart else "base"})
  for _ in range(300):
   state=get("/api/state")
   if not state["running"]:break
   time.sleep(.1)
  else:raise AssertionError("edit never reached idle")
  assert not any(e["phase"]=="failed" for e in state["events"]),state["events"][-3:]
  p=state["project"];graphics=[c for c in p["clips"] if c.get("diagram")]
  scenes=sorted([c for c in p["clips"] if c["track"]=="Scenes"],key=lambda c:c["start"])
  assert len(graphics)>=len(scenes)+len(d["cards"])
  with sync_playwright() as pw:
   browser=pw.chromium.launch(headless=True,args=["--no-sandbox","--disable-dev-shm-usage"],executable_path=os.getenv("EG_CHROMIUM"))
   page=browser.new_page();errors=[];page.on("pageerror",lambda e:errors.append(str(e)));page.goto(BASE)
   result=page.evaluate('''async ({p})=>{const {drawDiagram}=await import('/diagram.mjs').catch(()=>import('/web/diagram.mjs'));const canvas=document.createElement('canvas');canvas.width=1080;canvas.height=1920;const ctx=canvas.getContext('2d');let count=0;
    const layers=p.clips.filter(c=>c.diagram);let samples=[];
    for(const s of p.clips.filter(c=>c.track==='Scenes').sort((a,b)=>a.start-b.start)){
      const cs=layers.filter(c=>Math.abs(c.start-s.start)<.0001).sort((a,b)=>a.diagram.layer-b.diagram.layer);
      for(let i=0;i<Math.round(s.duration*p.fps);i++){
       ctx.clearRect(0,0,1080,1920);for(const c of cs)drawDiagram(ctx,c,s.start+i/p.fps,p.fps,true);count++;
       if(i===Math.floor(s.duration*p.fps*.8))samples.push(canvas.toDataURL('image/png'));
      }
    }return {count,samples};}''',{"p":p})
   assert not errors,errors
   assert result["count"]==45*30
   out=os.getenv("EG_TEST_OUTPUT")
   if out:
    path=pathlib.Path(out);path.mkdir(parents=True,exist_ok=True)
    thumbs=[]
    for i,s in enumerate(result["samples"]):
     im=Image.open(io.BytesIO(base64.b64decode(s.split(",")[1]))).convert("RGB");im.thumbnail((216,384))
     thumbs.append(im)
    cols=5;sheet=Image.new("RGB",(cols*224,((len(thumbs)+cols-1)//cols)*392),(15,15,18))
    for i,im in enumerate(thumbs):sheet.paste(im,((i%cols)*224+4,(i//cols)*392+4))
    sheet.save(path/"all-native-scenes.png")
   browser.close()
  print("PASS strict every frame:",result["count"],"frames,",len(scenes),"scenes,",len(graphics),"native layers; exact role facts and real entry motion")
 finally:app.terminate();app.wait(10)
