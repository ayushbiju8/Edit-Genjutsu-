"""Real moving source, lower-resolution proxy, source-in and frame-accurate original export.

All imagery is generated locally. The test observes actual Canvas video sources
and validates decoded pixels, not merely the declared export policy.
"""
import hashlib, json, math, os, pathlib, shutil, subprocess, tempfile, time, urllib.error, urllib.request, uuid
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1];BASE="http://127.0.0.1:17888"
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
def make_source(path):
    # 60 unique frames, moving green marker, changing colored background.
    cmd=["ffmpeg","-v","error","-y","-f","rawvideo","-pix_fmt","rgb24","-s","960x540","-r","30","-i","-","-c:v","libvpx","-deadline","realtime","-cpu-used","6","-threads","2","-crf","12","-b:v","0","-pix_fmt","yuv420p",str(path)]
    proc=subprocess.Popen(cmd,stdin=subprocess.PIPE)
    try:
        for n in range(60):
            color=[(155,40,55),(30,65,155),(115,35,155)][n//20]
            im=Image.new("RGB",(960,540),color);d=ImageDraw.Draw(im)
            x=240+n*8;d.rectangle((x-20,240,x+20,300),fill=(20,245,20))
            proc.stdin.write(im.tobytes())
        proc.stdin.close()
        assert proc.wait(timeout=30)==0
    finally:
        if proc.poll() is None:proc.kill();proc.wait()
def expected_x(frame,canvas_width):
    # Contain geometry: 746/960 logical scaling; source marker y=270.
    return (540+math.cos(-.035)*(746/960)*(240+frame*8-480))*canvas_width/1080
def marker(pic):
    w,h=pic.size
    x0,x1=int(.19*w),int(.83*w);y0,y1=int((1060-120)*w/1080),int((1060+120)*w/1080)
    coords=[x for y in range(y0,y1) for x in range(x0,x1) if (lambda c:c[1]>175 and c[0]<100 and c[2]<120)(pic.getpixel((x,y)))]
    assert len(coords)>5,("green marker missing",pic.size)
    return sum(coords)/len(coords)
with tempfile.TemporaryDirectory(prefix="eg-proxy-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";original=root/"moving.webm";make_source(original)
    original_hash=hashlib.sha256(original.read_bytes()).hexdigest()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT="17888"),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None,content_type="application/json"):
        headers={}
        if body is not None:
            headers={"X-EG-Token":token,"Content-Type":content_type}
            if isinstance(body,dict):body=json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=30))
    def state():return req("/api/state")
    def edit(command):return req("/api/edit",{"revision":state()["project"]["revision"],"command":command})
    def status(id):return next(s for s in req("/api/video/proxies")["items"] if s["id"]==id)
    def wait_status(id,desired):
        for _ in range(240):
            s=status(id)
            if s["status"] in desired:return s
            time.sleep(.125)
        raise AssertionError(status(id))
    def upload(path):
        body=b'--egfixture\r\nContent-Disposition: form-data; name="file"; filename="'+path.name.encode()+b'"\r\nContent-Type: video/webm\r\n\r\n'+path.read_bytes()+b'\r\n--egfixture--\r\n'
        return req("/api/upload",body,"multipart/form-data; boundary=egfixture")["asset"]
    try:
        for _ in range(80):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("Editor unavailable")
        initial_project=state()["project_id"]
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1440,"height":900})
            # Instrument the actual video element passed to Canvas.drawImage.
            page.add_init_script("""window.__videoDraws=[];const oldDraw=CanvasRenderingContext2D.prototype.drawImage;
CanvasRenderingContext2D.prototype.drawImage=function(source,...args){if(source instanceof HTMLVideoElement){window.__videoDraws.push({url:source.currentSrc,width:this.canvas.width,time:source.currentTime});if(window.__videoDraws.length>2000)window.__videoDraws.shift()}return oldDraw.call(this,source,...args)};""")
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files(str(original))
            page.wait_for_function("!document.querySelector('#videoProxyPanel').hidden",timeout=15000)
            asset=state()["project"]["assets"][0];assert asset["kind"]=="video" and abs(asset["duration"]-2)<.05,asset
            aid=asset["id"];assert hashlib.sha256((data/asset["url"].lstrip("/")).read_bytes()).hexdigest()==original_hash
            edit({"op":"reset","title":"Proxy timing","duration":1.5,"brief":"Synthetic video"})
            cid=uuid.uuid4().hex
            edit({"op":"add","clip":{"id":cid,"track":"Media","start":0,"duration":1.5,"asset_id":aid,"style":"media","motion":"none","source_in":.2,"effects":{"fit":"contain","frame":False}}})
            page.wait_for_selector(f'.clip[data-id="{cid}"]')
            def frame_at(frame,expected_url,label):
                page.evaluate("window.__videoDraws=[]")
                page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",frame/30)
                # Force exact paused redraw even when seek target equals current frame.
                page.wait_for_timeout(250)
                page.wait_for_function("(a)=>window.__videoDraws.some(d=>d.width===540&&d.url.endsWith(a[0])&&Math.abs(d.time-a[1])<.01)",arg=[expected_url,.2+frame/30],timeout=15000)
                # Draw instrumentation fires inside the offscreen compositor,
                # before it publishes to the visible canvas. Wait for actual
                # pixels (not a fixed sleep) under concurrent CPU load.
                expected=expected_x(frame+6,540)
                try:
                    page.wait_for_function("""expected=>{const c=document.querySelector('#canvas'),w=c.width,x0=Math.floor(.19*w),x1=Math.floor(.83*w),y0=Math.floor((1060-120)*w/1080),y1=Math.floor((1060+120)*w/1080),d=c.getContext('2d').getImageData(x0,y0,x1-x0,y1-y0).data;let n=0,total=0;for(let i=0;i<d.length;i+=4){if(d[i+1]>175&&d[i]<100&&d[i+2]<120){total+=x0+(i/4)%(x1-x0);n++}}return n>5&&Math.abs(total/n-expected)<3.2}""",arg=expected,timeout=10000)
                except Exception as error:
                    print("Canvas publish failed",frame,expected,page.evaluate("window.__videoDraws.slice(-10)"),page.locator("#timecode").text_content(),flush=True)
                    raise error
                out=root/(label+".png")
                raw=page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1]
                import base64
                out.write_bytes(base64.b64decode(raw))
                center=marker(Image.open(out).convert("RGB"));expected=expected_x(frame+6,540)
                assert abs(center-expected)<3.2,(frame,center,expected)
                return center
            # Do not request frame zero first; preceding snapshot may already have painted it.
            original_centers={f:frame_at(f,asset["url"],f"source-{f}") for f in [14,29,44,0]}
            page.locator("#videoProxyPanel summary").click()
            page.locator("#proxyMake").click()
            proxy=wait_status(aid,{"ready","failed","cancelled"});assert proxy["status"]=="ready",proxy
            purl=proxy["url"];assert purl.startswith("/proxies/"),proxy
            pfile=data/purl.lstrip("/")
            meta=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","format=duration:stream=width,height,codec_name","-of","json",str(pfile)]))
            assert (meta["streams"][0]["width"],meta["streams"][0]["height"],meta["streams"][0]["codec_name"])==(640,360,"vp8"),meta
            assert abs(float(meta["format"]["duration"])-2)<.1
            with urllib.request.urlopen(urllib.request.Request(BASE+purl,headers={"Range":"bytes=0-127"})) as response:
                assert response.status==206 and len(response.read())==128
            page.wait_for_function("document.querySelector('#proxyStatus').textContent.includes('ready')",timeout=10000)
            proxy_centers={f:frame_at(f,purl,f"proxy-{f}") for f in [14,29,44,0]}
            assert all(abs(original_centers[f]-proxy_centers[f])<2.5 for f in original_centers),(original_centers,proxy_centers)
            page.locator("#proxyUse").uncheck()
            frame_at(21,asset["url"],"proxy-disabled")
            page.locator("#proxyUse").check()
            frame_at(22,purl,"proxy-enabled")
            page.screenshot(path=str(root/"proxy-workspace.png"))
            page.evaluate("window.__videoDraws=[]")
            page.locator("#exportQuality").select_option("720p");started=time.monotonic();page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=240000)
            url=page.locator("#resultLink").get_attribute("href");assert url and url.endswith(".mp4"),page.locator("#exportProgress").text_content()
            draws=page.evaluate("window.__videoDraws.filter(d=>d.width===720)")
            # Compositor drew the full original at all 45 export frame timestamps.
            assert len(draws)==45 and all(d["url"].endswith(asset["url"]) for d in draws),draws
            assert all(abs(d["time"]-(.2+i/30))<.01 for i,d in enumerate(draws)),draws
            movie=data/url.lstrip("/")
            if not movie.exists():movie=root/"render.mp4";movie.write_bytes(urllib.request.urlopen(BASE+url,timeout=30).read())
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(movie)]))["streams"][0]
            assert (info["width"],info["height"],int(info["nb_frames"]))==(720,1280,45),info
            # Check every decoded frame, not only four samples. A one-frame
            # lag moves the marker ~4.14 px at 720p; require <half a frame
            # displacement so duplicates cannot masquerade as JPEG/MP4 error.
            frames=root/"decoded";frames.mkdir()
            subprocess.run(["ffmpeg","-v","error","-threads","1","-i",str(movie),"-threads","1",str(frames/"%03d.png")],check=True)
            paths=sorted(frames.glob("*.png"));assert len(paths)==45
            max_error=0.
            for f,out in enumerate(paths):
                center=marker(Image.open(out).convert("RGB"))
                error=abs(center-expected_x(f+6,720));max_error=max(max_error,error)
                assert error<1.8,(f,center,expected_x(f+6,720))
            print(f"All 45 decoded markers within {max_error:.3f}px",flush=True)
            for f in [0,14,29,44]:shutil.copy2(paths[f],root/f"encoded-{f}.png")
            assert hashlib.sha256((data/asset["url"].lstrip("/")).read_bytes()).hexdigest()==original_hash
            elapsed=time.monotonic()-started
            # Cancellation of an actual encoding child and derived file cleanup.
            long=root/"cancel.webm"
            subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=purple:s=640x360:r=30:d=20","-c:v","libvpx","-deadline","realtime","-cpu-used","6","-threads","2",str(long)],check=True)
            other=upload(long);oid=other["id"]
            assert req(f"/api/video/{oid}/proxy",{})["status"]=="encoding"
            assert req(f"/api/video/{oid}/proxy/cancel",{})["status"]=="cancelling"
            stopped=wait_status(oid,{"cancelled","failed","ready"});assert stopped["status"]=="cancelled",stopped
            assert not list((data/"proxies").glob(oid+"*")),list((data/"proxies").iterdir())
            # Project gate: derived cached media cannot be requested in a different project.
            req("/api/projects",{"label":"Separate project"})
            try:urllib.request.urlopen(BASE+purl);raise AssertionError("Proxy leaked across projects")
            except urllib.error.HTTPError as e:assert e.code==404
            assert req("/api/video/proxies")["items"]==[]
            req("/api/projects/open",{"id":initial_project});assert status(aid)["status"]=="ready"
            assert not errors,errors
            print(f"PASS: moving source {original_centers}; proxy {proxy_centers}; 45 original-source encoded frames, correct source-in, cancellation + project isolation, {elapsed:.1f}s export")
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True)
                for path in list(root.glob("*.png"))+[movie]:shutil.copy2(path,out/path.name)
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10)
