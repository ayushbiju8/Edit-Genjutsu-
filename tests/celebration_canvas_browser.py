"""Actual Chromium Canvas renderer, both aspects, original solid fixture.
No app/server build or user media needed; app integration tested separately.
"""
import json,os,pathlib,threading,base64,io
from functools import partial
from http.server import SimpleHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image,ImageChops,ImageStat
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
class Quiet(SimpleHTTPRequestHandler):
 def log_message(self,*args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),partial(Quiet,directory=str(ROOT/'web')));threading.Thread(target=server.serve_forever,daemon=True).start()
BASE=f"http://127.0.0.1:{server.server_port}"
styles=["celebrate_balloons","celebrate_confetti","celebrate_glow","celebrate_sticker","celebrate_sparkle"]
def mae(a,b):return sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)/3
def decode(raw):return Image.open(io.BytesIO(base64.b64decode(raw.split(",")[1]))).convert("RGB")
try:
 with sync_playwright() as p:
  opt=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
  if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
  b=p.chromium.launch(**opt);page=b.new_page();page.goto(BASE+"/motion.mjs")
  # Browser page starts on an ordinary same-origin module URL, then actual
  # module import and Canvas drawing execute in Chromium.
  page.evaluate('''async()=>{window.celebration=await import('/celebration.mjs')}''')
  results=[]
  for W,H in [(1080,1920),(1920,1080)]:
   w,h=W//2,H//2;base=Image.new("RGB",(w,h),(85,91,102))
   safe=(round(w*.22),round(h*.20),round(w*.78),round(h*.75))
   def frame(style,t):
    return decode(page.evaluate("""({W,H,style,t})=>{
      const canvas=document.createElement('canvas');canvas.width=W/2;canvas.height=H/2;
      const ctx=canvas.getContext('2d',{alpha:false});ctx.fillStyle='rgb(85,91,102)';ctx.fillRect(0,0,canvas.width,canvas.height);
      ctx.setTransform(canvas.width/W,0,0,canvas.height/H,0,0);
      window.celebration.drawCelebration(ctx,{id:'0123456789abcdef0123456789abcdef',track:'Graphics',style,start:0,duration:4,text:'Make a wish',color:'#f6c96f',motion:'none',opacity:1,x:0,y:0,scale:1,rotation:0},t,30,{canvasW:W,canvasH:H});
      return canvas.toDataURL('image/png');
     }""",dict(W=W,H=H,style=style,t=t)))
   for style in styles:
    a=frame(style,1.2);c=frame(style,1.8);same=frame(style,1.2)
    assert a.tobytes()==same.tobytes(),(style,W,"nondeterminism")
    # Center remains exact source pixels, not visually occluded.
    assert a.crop(safe).tobytes()==base.crop(safe).tobytes(),(style,W,"center modified",mae(a.crop(safe),base.crop(safe)))
    assert c.crop(safe).tobytes()==base.crop(safe).tobytes(),(style,W,"center modified second")
    changed=sum(x!=y for x,y in zip(a.getdata(),base.getdata()))
    moving=sum(x!=y for x,y in zip(a.getdata(),c.getdata()))
    assert changed>70 and moving>30,(style,W,changed,moving)
    assert frame(style,0).tobytes()==base.tobytes()
    results.append(dict(style=style,aspect=f"{W}x{H}",changed_pixels=changed,moving_pixels=moving,center_exact=True,deterministic=True))
  b.close()
 print(json.dumps({"status":"PASS","results":results},indent=2))
finally:server.shutdown()
