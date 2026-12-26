"""Exercise actual editor controls and pixel parity for frame-bounded Scene dips.

Uses original solid-color image, synthetic local project and production routes.
EG_BINARY can point at the integrated release; no provider or account required.
"""
import base64, copy, io, json, os, pathlib, subprocess, tempfile, threading, time, urllib.request, uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17917"))
BASE=f"http://127.0.0.1:{PORT}"
BIN=os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
PLAN={"title":"Directed transition","scenes":[
    {"headline":"Origin","detail":"First idea","creative":{"transition":{"kind":"dip_black","frames":6}}},
    {"headline":"Change","detail":"New idea","creative":{"transition":{"kind":"dip_white","frames":6}}},
    {"headline":"Close","detail":"Finish","creative":{"transition":{"kind":"dip_black","frames":4}}}]}
requests=[]
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        requests.append(body["messages"][0]["content"])
        plan=copy.deepcopy(PLAN)
        if len(requests)>1:plan["scenes"][1]["creative"]["transition"]["frames"]=61
        raw=json.dumps({"choices":[{"message":{"content":json.dumps(plan)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
    def log_message(self,*args):pass
with tempfile.TemporaryDirectory(prefix="eg-transition-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";asset_file=root/"solid.png"
    Image.new("RGB",(560,420),(220,45,65)).save(asset_file)
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Handler);threading.Thread(target=gateway.serve_forever,daemon=True).start()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT),EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="mock-key",EG_LLM_MODEL="mock-free"),stdout=subprocess.DEVNULL)
    def get(path):return json.load(urllib.request.urlopen(BASE+path,timeout=4))
    def state():return get("/api/state")["project"]
    try:
        for _ in range(100):
            try:session=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("editor failed to start")
        project_id=get("/api/state")["project_id"]
        def edit(command):
            req=urllib.request.Request(BASE+"/api/edit",json.dumps({"revision":state()["revision"],"command":command}).encode(),{"Content-Type":"application/json","X-EG-Token":session["token"],"X-EG-Project":project_id})
            return json.load(urllib.request.urlopen(req,timeout=5))
        def clip(id):return next(c for c in state()["clips"] if c["id"]==id)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files(str(asset_file))
            page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===1",timeout=15000)
            asset=state()["assets"][0]
            edit({"op":"reset","title":"Transition pixel test","duration":2,"brief":"Original fixture"})
            first,second,media,captions=[uuid.uuid4().hex for _ in range(4)]
            for id,track,start,duration,text,style,asset_id in [
                (first,"Scenes",0,1,"Opening","paper",""),
                (second,"Scenes",1,1,"Closing","paper",""),
                (media,"Media",0,2,"","media",asset["id"]),
                (captions,"Captions",0,2,"Caption","paper","")]:
                edit({"op":"add","clip":{"id":id,"track":track,"start":start,"duration":duration,"text":text,"style":style,"asset_id":asset_id,"motion":"none","color":"#bdec55"}})
            page.wait_for_function("document.querySelectorAll('.clip').length===4")
            def frame_at(frame):
                page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",frame/30)
                page.wait_for_timeout(400)
                raw=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            # Capture untouched reference at the SAME frame (no generated motion ambiguity).
            frames=[24,27,29,30,31,33,36]
            old={f:frame_at(f) for f in frames}
            assert old[30].getpixel((270,530))[0]>170
            page.locator(f'.clip[data-id="{second}"]').click()
            page.locator("#sceneTransition summary").click()
            page.locator("#transitionKind").select_option("dip_black")
            page.locator("#transitionFrames").fill("6")
            page.locator("#apply").click()
            page.wait_for_function("document.querySelector('#transitionHint').textContent.includes('12 frames total')")
            assert clip(second)["transition"]=={"kind":"dip_black","frames":6}
            black={f:frame_at(f) for f in frames}
            assert black[30].getextrema()==((0,0),(0,0),(0,0))
            for f in frames:
                factor=min(1,abs(f-30)/6)
                for xy in [(10,10),(270,530),(270,770),(270,925)]:
                    assert max(abs(a-round(b*factor)) for a,b in zip(black[f].getpixel(xy),old[f].getpixel(xy)))<=3,(f,xy)
            # Undo/redo via visible controls restores exact cut/transition pixels.
            page.locator("#undo").click()
            page.wait_for_function("document.querySelector('#transitionKind').value==='cut'")
            assert frame_at(30).tobytes()==old[30].tobytes()
            page.locator("#redo").click()
            page.wait_for_function("document.querySelector('#transitionKind').value==='dip_black'")
            assert frame_at(30).getextrema()==((0,0),(0,0),(0,0))
            # White peak and linear direction independently confirmed.
            page.locator("#transitionKind").select_option("dip_white")
            page.locator("#apply").click()
            page.wait_for_function("document.querySelector('#transitionHint').textContent.includes('12 frames total')")
            assert clip(second)["transition"]["kind"]=="dip_white"
            white={f:frame_at(f) for f in frames}
            assert white[30].getextrema()==((255,255),(255,255),(255,255))
            for f in frames:
                factor=min(1,abs(f-30)/6)
                for xy in [(10,10),(270,530),(270,770),(270,925)]:
                    assert max(abs(a-round(b*factor+255*(1-factor))) for a,b in zip(white[f].getpixel(xy),old[f].getpixel(xy)))<=3,(f,xy)
            # State and exact full-frame peak survive reload. Cursors don't replay edits.
            page.reload();page.wait_for_selector(f'.clip[data-id="{second}"]')
            assert frame_at(30).getextrema()==((255,255),(255,255),(255,255))
            assert page.locator('.agent-cursor[data-visible="true"]').count()==0
            page.locator(f'.clip[data-id="{second}"]').click()
            page.locator("#sceneTransition summary").click()
            assert page.locator("#transitionKind").input_value()=="dip_white"
            out=os.environ.get("EG_TEST_OUTPUT")
            if out:
                pathlib.Path(out).mkdir(parents=True,exist_ok=True)
                frame_at(33);page.screenshot(path=str(pathlib.Path(out)/"transition-inspector.png"))
            # Export through the real visible control; decode source-target frame parity.
            page.locator("#exportQuality").select_option("720p")
            page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=180000)
            url=page.locator("#resultLink").get_attribute("href");assert url.endswith(".mp4")
            movie=root/"render.mp4";movie.write_bytes(urllib.request.urlopen(BASE+url,timeout=15).read())
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(movie)]))["streams"][0]
            assert (info["width"],info["height"],int(info["nb_frames"]))==(720,1280,60),info
            for f in frames:
                path=root/f"encoded-{f}.png"
                subprocess.run(["ffmpeg","-v","error","-i",str(movie),"-vf",f"select=eq(n\\,{f})","-frames:v","1","-threads","1",str(path)],check=True)
                actual=Image.open(path).convert("RGB")
                for x,y in [(10,10),(270,530),(270,770),(270,925)]:
                    px=actual.getpixel((round(x*actual.width/white[f].width),round(y*actual.height/white[f].height)))
                    expected=white[f].getpixel((x,y))
                    assert max(abs(a-b) for a,b in zip(px,expected))<18,(f,x,y,px,expected)
            if out:
                import shutil
                shutil.copy(movie,pathlib.Path(out)/"white-dip.mp4")
            # Actual Generate button exercises the model response/validation and
            # worker's real committed target. First scene request is ignored.
            page.locator("#provider").select_option("freellm")
            page.locator("#duration").evaluate("el=>{const o=new Option('5 sec','5');el.add(o);el.value='5'}")
            page.locator("#brief").fill("Mock model scene transition test")
            page.evaluate("""() => {window.transitionTargets=[];window.transitionTimer=setInterval(()=>{
                for(const e of document.querySelectorAll('.agent-cursor[data-visible="true"]'))window.transitionTargets.push([e.dataset.worker,e.dataset.target,Number(e.dataset.seq)]);
            },40)}""")
            page.locator("#run").click()
            page.wait_for_function("document.querySelector('#run').disabled")
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=9",timeout=30000)
            snap=get("/api/state");generated=[c for c in snap["project"]["clips"] if c["track"]=="Scenes"]
            assert [c["transition"] for c in generated]==[{"kind":"cut","frames":0},{"kind":"dip_white","frames":6},{"kind":"dip_black","frames":4}]
            committed={e["seq"]:(e["worker"],e["target"]) for e in snap["events"] if e["phase"]=="committed" and e.get("target")}
            for c in generated[1:]:
                assert any(e["phase"]=="committed" and e["worker"]=="Script" and e.get("target")==c["id"] and "dip to" in e["message"] for e in snap["events"])
            samples=page.evaluate("window.transitionTargets");page.evaluate("clearInterval(window.transitionTimer)")
            assert any(worker=="Script" and target in [c["id"] for c in generated[1:]] and committed.get(seq)==(worker,target) for worker,target,seq in samples),samples
            for c,tone in zip(generated[1:],[255,0]):
                assert frame_at(round(c["start"]*30)).getextrema()==((tone,tone),)*3
            assert "dip_black" in requests[0] and "First scene must use cut" in requests[0]
            # A bad model plan must fail before replacing the existing project.
            before=state()["revision"]
            page.locator("#run").click()
            page.wait_for_function("document.querySelector('#run').disabled")
            page.wait_for_function("!document.querySelector('#run').disabled",timeout=20000)
            assert len(requests)==2 and state()["revision"]==before
            assert not errors,errors
            print("PASS real Scene transition UI, black/white preview whole-composite pixel ramps, undo/redo/reload, 60 encoded frames and MP4 parity; model-directed Script commits/cursors, invalid model plan rejected, no JS errors.")
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10);gateway.shutdown()
