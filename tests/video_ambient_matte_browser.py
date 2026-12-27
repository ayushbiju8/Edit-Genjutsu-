"""Actual local moving-frame video matte, both aspects and low-res proxy.
Real HTMLVideoElement + shared seekVideo/drawSource, and decoded H.264 proof.
No user source, reference source, external requests, or fake frames.
"""
import base64,json,os,pathlib,subprocess,tempfile,threading
from functools import partial
from http.server import SimpleHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
COLORS=[(188,47,58),(42,170,72),(57,78,205)]
def create_video(path,w,h):
    cmd=["ffmpeg","-v","error","-y","-f","rawvideo","-pix_fmt","rgb24","-s",f"{w}x{h}","-r","30","-i","-","-c:v","libvpx","-deadline","realtime","-cpu-used","6","-threads","2","-crf","12","-b:v","0","-pix_fmt","yuv420p",str(path)]
    proc=subprocess.Popen(cmd,stdin=subprocess.PIPE)
    try:
        for n in range(60):
            im=Image.new("RGB",(w,h),COLORS[n//20]);d=ImageDraw.Draw(im)
            x=int(w*(.18+.64*n/59));y=h//2
            d.rectangle((x-w//15,y-h//15,x+w//15,y+h//15),fill="#eee8c3")
            proc.stdin.write(im.tobytes())
        proc.stdin.close();assert proc.wait(timeout=30)==0
    finally:
        if proc.poll() is None:proc.kill();proc.wait()
def ff(*args):
    return subprocess.run(["ffmpeg","-hide_banner","-v","error","-threads","2",*map(str,args)],check=True,capture_output=True,timeout=90).stdout
class Quiet(SimpleHTTPRequestHandler):
    def log_message(self,*args):pass
with tempfile.TemporaryDirectory(prefix="eg-video-matte-") as temp:
    fixture=pathlib.Path(temp)
    # Put fixtures behind same-origin HTTP with a bounded directory mapping.
    class Handler(Quiet):
        def translate_path(self,path):
            if path in ("/wide.webm","/tall.webm","/wide-proxy.webm","/tall-proxy.webm"):
                return str(fixture/path[1:])
            return super().translate_path(path)
    for label,w,h in [("wide",640,360),("tall",360,640)]:
        create_video(fixture/f"{label}.webm",w,h)
        ff("-i",fixture/f"{label}.webm","-vf",f"scale={w//2}:{h//2}","-an","-c:v","libvpx","-deadline","realtime","-cpu-used",6,"-threads",2,"-crf",12,"-b:v",0,"-y",fixture/f"{label}-proxy.webm")
    server=ThreadingHTTPServer(("127.0.0.1",0),partial(Handler,directory=str(ROOT/"web")))
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with sync_playwright() as p:
            opt=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            b=p.chromium.launch(**opt);page=b.new_page()
            page.goto(f"http://127.0.0.1:{server.server_port}/motion.mjs")
            page.evaluate("""async()=>{
                window.effects=await import('/effects.mjs');window.proxy=await import('/proxy.mjs');
                window.cache=new Map();
                window.assets={};
                for(const label of ['wide','tall','wide-proxy','tall-proxy']){
                    const blob=await (await fetch('/'+label+'.webm')).blob();
                    assets[label]={id:label,name:label,kind:'video',url:URL.createObjectURL(blob)};
                }
                window.frameRender=(video,W,H,ambient,opacity=1,fit='contain',inset=null,fullBleed=true)=>{
                    const canvas=document.createElement('canvas');canvas.width=W/4;canvas.height=H/4;
                    const ctx=canvas.getContext('2d',{alpha:false});ctx.fillStyle='#29354b';ctx.fillRect(0,0,canvas.width,canvas.height);
                    ctx.setTransform(.25,0,0,.25,0,0);
                    const clip={start:0,duration:2,track:'Media',motion:'none',scale:1,x:0,y:0,rotation:0,opacity,effects:{fit,frame:false,ambient,inset}};
                    const begin=performance.now();effects.drawSource(ctx,video,clip,0,30,{canvasW:W,canvasH:H,fullBleed,mediaY:960,mediaScale:1},'#fff',canvas.width);
                    return {canvas,ctx,elapsed:performance.now()-begin};
                }
            }""")
            results=[]
            for W,H,label in [(1080,1920,"wide"),(1920,1080,"tall")]:
                dest=fixture/f"frames-{label}";dest.mkdir()
                report=page.evaluate("""async({W,H,label})=>{
                    const video=await proxy.loadVisualAsset(assets[label],true,cache),small=await proxy.loadVisualAsset(assets[label+'-proxy'],true,cache);
                    const w=W/4,h=H/4,k=Math.min(w/video.videoWidth,h/video.videoHeight),bw=video.videoWidth*k,bh=video.videoHeight*k;
                    const pixels=r=>r.ctx.getImageData(0,0,w,h).data;
                    const exact=(a,b)=>a.length===b.length&&a.every((v,i)=>v===b[i]);
                    const sample=r=>{const p=r.ctx.getImageData(12,12,8,8).data;const sums=[0,0,0];for(let i=0;i<p.length;i+=4)for(let j=0;j<3;j++)sums[j]+=p[i+j]/64;return sums};
                    const frames=[0,25,12,47,5,39,59],colorExpect=[0,1,0,2,0,1,2];
                    let checked=0,barColors=[],proxyColors=[],maxMs=0;
                    for(let i=0;i<frames.length;i++){
                        for(const [source,isProxy] of [[video,false],[small,true]]){
                            await proxy.seekVideo(source,frames[i]/30);
                            const a=frameRender(source,W,H,false),m=frameRender(source,W,H,true),repeat=frameRender(source,W,H,true),half=frameRender(source,W,H,true,.5),oldHalf=frameRender(source,W,H,false,.5);
                            const pa=pixels(a),pm=pixels(m),ph=pixels(half),po=pixels(oldHalf);
                            let n=0,changed=0;
                            for(let y=0;y<h;y++)for(let x=0;x<w;x++){
                                const idx=(y*w+x)*4;
                                const inside=Math.abs(x+.5-w/2)<bw/2-2&&Math.abs(y+.5-h/2)<bh/2-2;
                                if(inside){n++;for(let j=0;j<4;j++)if(pa[idx+j]!==pm[idx+j]||ph[idx+j]!==po[idx+j])throw Error('Foreground changed at '+frames[i])}
                                else if(pa[idx]!==pm[idx]||pa[idx+1]!==pm[idx+1]||pa[idx+2]!==pm[idx+2])changed++;
                            }
                            checked+=n;
                            if(changed<1000||!exact(pm,pixels(repeat))||!exact(pixels(frameRender(source,W,H,true,0)),pixels(frameRender(source,W,H,false,0)))||
                              !exact(pixels(frameRender(source,W,H,true,1,'cover')),pixels(frameRender(source,W,H,false,1,'cover')))||
                              !exact(pixels(frameRender(source,W,H,true,1,'contain',{x:.1,y:.1,width:.8,height:.8})),pixels(frameRender(source,W,H,false,1,'contain',{x:.1,y:.1,width:.8,height:.8})))||
                              !exact(pixels(frameRender(source,W,H,true,1,'contain',null,false)),pixels(frameRender(source,W,H,false,1,'contain',null,false)))||
                              !exact(frameRender(source,H,W,true).ctx.getImageData(0,0,h,w).data,frameRender(source,H,W,false).ctx.getImageData(0,0,h,w).data))throw Error('Matte gate or deterministic draw failed');
                            const color=sample(m),dominant=color.indexOf(Math.max(...color));
                            if(dominant!==colorExpect[i]||Math.max(...color)>120)throw Error('Stale or overly vivid matte '+frames[i]+' '+color);
                            (isProxy?proxyColors:barColors).push(color);maxMs=Math.max(maxMs,m.elapsed);
                        }
                    }
                    for(let i=0;i<barColors.length;i++)if(barColors[i].some((v,j)=>Math.abs(v-proxyColors[i][j])>8))throw Error('Original/proxy matte color mismatch');
                    return {checked_foreground_pixels:checked,bar_rgb:barColors,proxy_bar_rgb:proxyColors,max_canvas_draw_submission_ms:maxMs};
                }""",dict(W=W,H=H,label=label))
                # Render strict original at all 60 timestamps, then decode actual H.264.
                for n in range(60):
                    data=page.evaluate("""async({W,H,label,n})=>{
                        const video=await proxy.loadVisualAsset(assets[label],true,cache);await proxy.seekVideo(video,n/30);
                        return frameRender(video,W,H,true).canvas.toDataURL('image/jpeg',.93);
                    }""",dict(W=W,H=H,label=label,n=n))
                    (dest/f"{n:03}.jpg").write_bytes(base64.b64decode(data.split(",")[1]))
                movie=fixture/f"matte-{label}.mp4"
                ff("-framerate",30,"-i",dest/"%03d.jpg","-c:v","libx264","-pix_fmt","yuv420p","-y",movie)
                raw=ff("-i",movie,"-vf","crop=8:8:12:12","-an","-pix_fmt","rgb24","-f","rawvideo","-")
                frame=8*8*3;assert len(raw)==60*frame,(label,len(raw))
                for n in range(60):
                    block=raw[n*frame:(n+1)*frame]
                    avg=[sum(block[j::3])/64 for j in range(3)]
                    assert avg.index(max(avg))==n//20,(n,avg)
                    assert max(avg)<120,(n,avg)
                results.append(dict(aspect=f"{W}x{H}",decoded_h264_frames=60,**report))
            b.close()
        print(json.dumps({"status":"PASS","results":results},indent=2))
    finally:server.shutdown()
