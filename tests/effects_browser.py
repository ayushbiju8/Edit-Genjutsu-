"""Real imported layers, inspector grading/fit, opacity keys and encoded pixel parity.

Run after cargo build, or point EG_TEST_BINARY at the integrated debug binary.
Fixtures are original solid-color images; no external media or account.
"""
import base64,io,json,os,pathlib,shutil,subprocess,tempfile,time,urllib.request,uuid
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from threading import Thread
from PIL import Image
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1];BASE="http://127.0.0.1:17887"
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
PLAN={"title":"Model-directed grade","scenes":[
    {"headline":"Opening","detail":"Original opening","creative":{"visual":"asset_2","effects":{"fit":"contain","brightness":0.8,"saturation":0,"frame":False,"layer":2}}},
    {"headline":"Second","detail":"Original second","creative":{"visual":"asset_1"}},
    {"headline":"Closing","detail":"Original closure","creative":{"visual":"rings"}}
]}
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        raw=json.dumps({"choices":[{"message":{"content":json.dumps(PLAN)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
    def log_message(self,*args):pass
with tempfile.TemporaryDirectory(prefix="eg-effects-") as tmp:
    root=pathlib.Path(tmp);data=root/"data"
    red=root/"base.png";blue=root/"ultrawide.png"
    Image.new("RGB",(900,680),(218,38,45)).save(red)
    Image.new("RGB",(900,200),(18,143,224)).save(blue)
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Handler);Thread(target=gateway.serve_forever,daemon=True).start()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT="17887",EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="mock-key",EG_LLM_MODEL="mock-free"),stdout=subprocess.DEVNULL)
    def get(path):return json.load(urllib.request.urlopen(BASE+path,timeout=2))
    try:
        for _ in range(80):
            try:session=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("Editor did not start")
        def state():return get("/api/state")["project"]
        def edit(command):
            req=urllib.request.Request(BASE+"/api/edit",json.dumps({"revision":state()["revision"],"command":command}).encode(),{"Content-Type":"application/json","X-EG-Token":session["token"]})
            return json.load(urllib.request.urlopen(req,timeout=5))
        def clip(id):return next(c for c in state()["clips"] if c["id"]==id)
        def wait_clip(id,predicate):
            for _ in range(80):
                current=clip(id)
                if predicate(current):return current
                time.sleep(.1)
            raise AssertionError(clip(id))
        def is_red(c):return c[0]>175 and c[1]<90 and c[2]<100
        def is_gray(c):return 65<sum(c)/3<170 and max(c)-min(c)<9
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files([str(red),str(blue)])
            page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===2",timeout=15000)
            assets=state()["assets"];assert [a["name"] for a in assets]==[red.name,blue.name]
            edit({"op":"reset","title":"Layer parity","duration":2,"brief":"Original test"})
            bottom,top=uuid.uuid4().hex,uuid.uuid4().hex
            for id,asset in [(bottom,assets[0]),(top,assets[1])]:
                edit({"op":"add","clip":{"id":id,"track":"Media","start":0,"duration":2,"asset_id":asset["id"],"style":"media","motion":"none","color":"#bdec55"}})
            page.wait_for_function("document.querySelectorAll('.clip').length===2")
            def frame_at(frame,label=None):
                page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",frame/30)
                # Wait until the asynchronous compositor painted the scrubbed frame.
                page.wait_for_timeout(450)
                raw=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
                if label:(root/(label+".png")).write_bytes(raw)
                return Image.open(io.BytesIO(raw)).convert("RGB")
            # On project order ties the last layer is initially visible.
            initial=frame_at(15);assert initial.getpixel((270,530))[2]>175
            page.locator(f'.clip[data-id="{top}"]').click()
            page.locator("#mediaEffects summary").click()
            # The layer picker selects clips buried underneath overlapping DOM clips.
            page.locator("#effectLayerClip").select_option(bottom)
            assert page.locator("#effectLayerClip").input_value()==bottom
            page.locator("#effectLayerClip").select_option(top)
            page.locator("#effectLayer").fill("-1");page.locator("#apply").click()
            wait_clip(top,lambda c:c["effects"]["layer"]==-1)
            assert is_red(frame_at(15).getpixel((270,530)))
            # Effects controls affect actual imported pixels, not just settings.
            page.locator("#effectLayer").fill("2")
            page.locator("#effectFit").select_option("contain")
            page.locator("#effectFrame").uncheck()
            page.locator("#effectBrightness").fill("0.8")
            page.locator("#effectSaturation").fill("0")
            page.locator("#apply").click()
            changed=wait_clip(top,lambda c:c["effects"]["layer"]==2 and c["effects"]["saturation"]==0)
            assert changed["effects"]["fit"]=="contain" and not changed["effects"]["frame"]
            gray=frame_at(15,"graded");assert is_gray(gray.getpixel((270,530))),gray.getpixel((270,530))
            assert is_red(gray.getpixel((270,430))),gray.getpixel((270,430))
            # Exact visible frame fade: first/last frame show lower layer, middle shows gray.
            page.locator("#fadeEffects summary").click()
            page.locator("#effectFade").select_option("both")
            page.locator("#effectFadeFrames").fill("15")
            page.locator("#effectFadeApply").click()
            saved=wait_clip(top,lambda c:len(c.get("keyframes",[]))==4)
            assert [(k["frame"],k["value"]) for k in saved["keyframes"]]==[(0,0),(15,1),(44,1),(59,0)]
            colors={}
            for frame,label in [(0,"first"),(7,"blend"),(15,"middle"),(59,"last")]:
                image=frame_at(frame,label);colors[frame]=image.getpixel((270,530))
            assert is_red(colors[0]) and is_red(colors[59]) and is_gray(colors[15]),colors
            assert colors[15][0]<colors[7][0]<colors[0][0] and colors[0][1]<colors[7][1]<colors[15][1],colors
            page.screenshot(path=str(root/"effects-inspector.png"))
            page.locator("#exportQuality").select_option("720p");started=time.monotonic();page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=120000)
            url=page.locator("#resultLink").get_attribute("href");assert url and url.endswith(".mp4"),page.locator("#exportProgress").text_content()
            movie=data/url.lstrip("/")
            # The integrated project store may move exports; use authorized editor download if needed.
            if not movie.exists():
                movie=root/"render.mp4"
                movie.write_bytes(urllib.request.urlopen(BASE+url,timeout=10).read())
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(movie)]))["streams"][0]
            assert (info["width"],info["height"],int(info["nb_frames"]))==(720,1280,60),info
            for frame in colors:
                path=root/f"encoded-{frame}.png"
                subprocess.run(["ffmpeg","-v","error","-i",str(movie),"-vf",f"select=eq(n\\,{frame})","-frames:v","1","-threads","1",str(path)],check=True)
                pixel=Image.open(path).convert("RGB").getpixel((360,707))
                assert max(abs(a-b) for a,b in zip(pixel,colors[frame]))<18,(frame,pixel,colors[frame])
            elapsed=time.monotonic()-started
            # A mock provider makes an actual grade choice; worker commits the fields.
            # No live model, credentials or external service are used.
            req=urllib.request.Request(BASE+"/api/generate",json.dumps({"brief":"Original test","duration":5,"provider":"freellm"}).encode(),{"Content-Type":"application/json","X-EG-Token":session["token"]})
            json.load(urllib.request.urlopen(req,timeout=5))
            for _ in range(300):
                snap=get("/api/state")
                if not snap["running"]:break
                time.sleep(.1)
            else:raise AssertionError("Mock generation timed out")
            p=snap["project"]
            assert p["title"]==PLAN["title"],p
            first=next(c for c in p["clips"] if c["track"]=="Media")
            assert first["asset_id"]==assets[1]["id"]
            assert first["effects"]=={"layer":2,"fit":"contain","frame":False,"brightness":.8,"contrast":1.,"saturation":0.,"blur":0.},first
            assert any(e["worker"]=="Assets" and e["phase"]=="committed" and e.get("target")==first["id"] for e in snap["events"])
            assert not errors,errors
            print(f"PASS: real layer reorder, source contain, grading, exact fade keys, preview/export pixels {colors}, 60 frames, {elapsed:.1f}s, mock worker grade committed, no JS errors")
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True)
                for path in list(root.glob("*.png"))+[movie]:shutil.copy2(path,out/path.name)
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10);gateway.shutdown()
