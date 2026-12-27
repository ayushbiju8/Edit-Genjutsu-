"""Original synthetic still, real shared Canvas keyframes, H.264 decode.
No runtime project mutation: native command/undo integration tested separately.
"""
import base64,json,os,pathlib,subprocess,tempfile,threading
from functools import partial
from http.server import SimpleHTTPRequestHandler,ThreadingHTTPServer
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
class Quiet(SimpleHTTPRequestHandler):
 def log_message(self,*args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),partial(Quiet,directory=str(ROOT/"web")))
threading.Thread(target=server.serve_forever,daemon=True).start()
def ff(*args):
 return subprocess.run(["ffmpeg","-hide_banner","-v","error","-threads","2",*map(str,args)],check=True,capture_output=True,timeout=90).stdout
def decode(path):
 pixels=ff("-i",path,"-vf","scale=64:114,format=gray","-an","-f","rawvideo","-pix_fmt","gray","pipe:1")
 frame=64*114
 assert len(pixels)==150*frame,(path,len(pixels))
 return [pixels[i:i+frame] for i in range(0,len(pixels),frame)]
def mad(a,b):return sum(abs(x-y) for x,y in zip(a,b))/len(a)
try:
 with sync_playwright() as p,tempfile.TemporaryDirectory(prefix="eg-polish-") as directory:
  opt=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
  if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
  b=p.chromium.launch(**opt);page=b.new_page()
  page.goto(f"http://127.0.0.1:{server.server_port}/motion.mjs")
  page.evaluate("""async()=>{window.effects=await import('/effects.mjs');window.motion=await import('/motion.mjs');
   window.fixture=document.createElement('canvas');fixture.width=1200;fixture.height=800;
   const c=fixture.getContext('2d');c.fillStyle='#375674';c.fillRect(0,0,1200,800);
   for(let y=0;y<800;y+=40)for(let x=0;x<1200;x+=40){c.fillStyle=(x/40+y/40)%2?'#e3b05a':'#508ca0';c.fillRect(x,y,40,40)}
   c.fillStyle='#eaf1de';c.fillRect(490,270,220,260);c.fillStyle='#7d4c62';c.fillRect(550,330,100,140);
   window.image=new Image();image.src=fixture.toDataURL();await image.decode();
  }""")
  reports=[]
  for W,H in [(1080,1920),(1920,1080)]:
   folder=pathlib.Path(directory)/f"{W}x{H}";folder.mkdir()
   for mode in ["before","after"]:
    target=folder/mode;target.mkdir()
    for frame in range(150):
     data=page.evaluate("""({W,H,frame,mode})=>{
       const canvas=document.createElement('canvas');canvas.width=W/4;canvas.height=H/4;
       const ctx=canvas.getContext('2d',{alpha:false});ctx.fillStyle='black';ctx.fillRect(0,0,canvas.width,canvas.height);
       ctx.setTransform(.25,0,0,.25,0,0);
       const keyframes=mode==='after'?[{property:'scale',frame:0,value:1,curve:motion.LINEAR},{property:'scale',frame:149,value:1.06,curve:motion.LINEAR}]:[];
       const clip={start:0,duration:5,track:'Media',motion:'none',scale:1,x:0,y:0,opacity:1,rotation:0,effects:{fit:'cover',frame:false},keyframes};
       effects.drawSource(ctx,image,clip,frame/30,30,{fullBleed:true,canvasW:W,canvasH:H},'#ffffff',canvas.width);
       for(const [x,y] of [[0,0],[canvas.width-1,0],[0,canvas.height-1],[canvas.width-1,canvas.height-1]]) {
        const px=ctx.getImageData(x,y,1,1).data;if(px[0]+px[1]+px[2]<50)throw Error('Unexpected cover edge exposure');
       }
       return canvas.toDataURL('image/jpeg',.93);
      }""",dict(W=W,H=H,frame=frame,mode=mode))
     (target/f"{frame:03}.jpg").write_bytes(base64.b64decode(data.split(",")[1]))
    # Actual same JPEG→H.264 path as editor; inspect every decoded frame.
    ff("-framerate",30,"-i",target/"%03d.jpg","-c:v","libx264","-pix_fmt","yuv420p","-y",folder/f"{mode}.mp4")
   before=decode(folder/"before.mp4");after=decode(folder/"after.mp4")
   first=mad(before[0],after[0]);base=mad(before[0],before[-1]);end=mad(after[0],after[-1])
   moving=[mad(x,y) for x,y in zip(after[::15],after[15::15])]
   assert first<1 and base<1 and end>5 and min(moving)>1.5,(W,H,first,base,end,moving)
   reports.append({"aspect":f"{W}x{H}","decoded_frames_each":150,"before_first_last_MAE":base,"after_first_last_MAE":end,"after_half_second_MIN_MAE":min(moving),"first_frame_MAE":first,"no_black_corner_exposure":True})
  b.close()
 print(json.dumps({"status":"PASS","results":reports},indent=2))
finally:server.shutdown()
