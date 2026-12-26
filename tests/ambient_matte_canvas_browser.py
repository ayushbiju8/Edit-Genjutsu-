"""Actual shared Canvas compositor proof with synthetic solid/striped stills."""
import json,os,pathlib,threading
from functools import partial
from http.server import SimpleHTTPRequestHandler,ThreadingHTTPServer
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
class Quiet(SimpleHTTPRequestHandler):
 def log_message(self,*args):pass
server=ThreadingHTTPServer(("127.0.0.1",0),partial(Quiet,directory=str(ROOT/"web")))
threading.Thread(target=server.serve_forever,daemon=True).start()
try:
 with sync_playwright() as p:
  opt=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
  if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
  b=p.chromium.launch(**opt);page=b.new_page()
  page.goto(f"http://127.0.0.1:{server.server_port}/motion.mjs")
  results=page.evaluate("""async()=>{
    const {drawSource}=await import('/effects.mjs'),r=[];
    for(const [W,H] of [[1080,1920],[1920,1080]]){
      const source=document.createElement('canvas'); source.width=H/3;source.height=W/3;
      const c=source.getContext('2d');c.fillStyle='#d58e37';c.fillRect(0,0,source.width,source.height);
      for(let y=0;y<source.height;y+=12){c.fillStyle='#1a8eb9';c.fillRect(0,y,source.width,6)}
      const img=new Image();img.src=source.toDataURL();await img.decode();
      const spec={fullBleed:true,canvasW:W,canvasH:H};
      const clip={id:'synthetic',track:'Media',start:0,duration:2,motion:'none',scale:1,x:0,y:0,rotation:0};
      function render(ambient,opacity=1,fit='contain',inset=null,fullBleed=true){
        const canvas=document.createElement('canvas');canvas.width=W/3;canvas.height=H/3;
        const ctx=canvas.getContext('2d',{alpha:false});
        ctx.fillStyle='#29354b';ctx.fillRect(0,0,canvas.width,canvas.height);
        ctx.setTransform(1/3,0,0,1/3,0,0);
        drawSource(ctx,img,{...clip,opacity,effects:{ambient,fit,inset}},1,30,{...spec,fullBleed,mediaY:960,mediaScale:1},'#ffffff',canvas.width);
        return ctx.getImageData(0,0,canvas.width,canvas.height).data;
      }
      const w=W/3,h=H/3,k=Math.min(w/source.width,h/source.height),bw=source.width*k,bh=source.height*k;
      const exact=(a,b)=>a.every((v,i)=>v===b[i]);
      const a=render(false),m=render(true),repeat=render(true),half=render(true,.5),halfOld=render(false,.5);
      let changed=0,center=0,centerMismatch=0,halfDiff=0,matteLuma=0,matteCount=0;
      for(let y=0;y<h;y++)for(let x=0;x<w;x++){
        const i=(y*w+x)*4;
        const inside=Math.abs(x+.5-w/2)<bw/2-2&&Math.abs(y+.5-h/2)<bh/2-2;
        if(inside){
          center++;
          if(!exact(a.slice(i,i+4),m.slice(i,i+4))||!exact(half.slice(i,i+4),halfOld.slice(i,i+4)))centerMismatch++;
        }else if(!exact(a.slice(i,i+4),m.slice(i,i+4))){
          changed++;matteLuma+=(m[i]+m[i+1]+m[i+2])/3;matteCount++;
          if(!exact(half.slice(i,i+4),m.slice(i,i+4)))halfDiff++;
        }
      }
      if(centerMismatch||changed<1000||halfDiff<1000||!exact(m,repeat)||!exact(render(true,0),render(false,0))||
         !exact(render(true,1,'cover'),render(false,1,'cover'))||
         !exact(render(true,1,'contain',{x:.1,y:.1,width:.8,height:.8}),render(false,1,'contain',{x:.1,y:.1,width:.8,height:.8}))||
         !exact(render(true,1,'contain',null,false),render(false,1,'contain',null,false))||matteLuma/matteCount>120)
        throw Error(JSON.stringify({W,H,centerMismatch,changed,halfDiff,matteMean:matteLuma/matteCount}));
      r.push({W,H,center_pixels_exact:center,changed_matte_pixels:changed,matte_mean_rgb:matteLuma/matteCount,opacity_respected:true,deterministic:true});
    }
    return r;
  }""")
  b.close()
 print(json.dumps({"status":"PASS","results":results},indent=2))
finally:server.shutdown()
