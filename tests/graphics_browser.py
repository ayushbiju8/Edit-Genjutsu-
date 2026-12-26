"""Real native motion-card authoring/renderer/encoder and scoped planner tests.
Original synthetic values only; no paid provider, external media or account.
"""
import base64,copy,io,json,os,pathlib,subprocess,tempfile,threading,time,urllib.request,uuid
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17934"));BASE=f"http://127.0.0.1:{PORT}"
BIN=os.environ.get("EG_TEST_BINARY",os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu")))
PLAN={"title":"Original metrics","scenes":[
 {"headline":"Fixture A and B","detail":"Values supplied by test","creative":{"graphic":{"title":"Comparison","spec":{"kind":"comparison","items":[{"label":"Test A","value":35.5},{"label":"Test B","value":75}],"subtitle":"Original synthetic values","unit":"%","theme":"ink","anchor_x":.5,"anchor_y":.63,"width":.78,"layer":1,"entry_frames":12,"entry_ease":"linear"}}}},
 {"headline":"Story","detail":"No data in this scene"},
 {"headline":"Finish","detail":"Original conclusion"}]}
prompts=[]
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        prompts.append(body["messages"][0]["content"]);p=copy.deepcopy(PLAN)
        if len(prompts)>1:p["scenes"][0]["creative"]["graphic"]["spec"]["items"][1]["value"]=90
        data=json.dumps({"choices":[{"message":{"content":json.dumps(p)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data)
    def log_message(self,*args):pass

with tempfile.TemporaryDirectory(prefix="eg-graphics-") as tmp:
    root=pathlib.Path(tmp);data=root/"data"
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Handler);threading.Thread(target=gateway.serve_forever,daemon=True).start()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT),EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="fixture-key",EG_LLM_MODEL="fixture"),stdout=subprocess.DEVNULL)
    try:
        def get(path):
            with urllib.request.urlopen(BASE+path,timeout=5) as r:return json.load(r)
        for _ in range(100):
            try:s=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise AssertionError("service unavailable")
        pid=get("/api/state")["project_id"]
        def state():return get("/api/state")
        def project():return state()["project"]
        def req(path,payload):
            with urllib.request.urlopen(urllib.request.Request(BASE+path,json.dumps(payload).encode(),{"Content-Type":"application/json","X-EG-Token":s["token"],"X-EG-Project":pid}),timeout=15) as r:return json.load(r)
        def edit(command):return req("/api/edit",{"revision":project()["revision"],"command":command})
        edit({"op":"reset","title":"Motion card fixture","duration":2,"brief":"Original fixture"})
        with sync_playwright() as pw:
            opts={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]}
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):opts["args"].append("--single-process")
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator(".asset-card").filter(has_text="Data bars").click()
            page.wait_for_selector("#motionCard:not([hidden])");assert page.locator("#motionCard").evaluate("el=>el.open")
            page.locator("#clipText").fill("Original comparison")
            page.locator("#graphicSubtitle").fill("Two synthetic test values")
            page.locator("#graphicLabel0").fill("Test A");page.locator("#graphicValue0").fill("25")
            page.locator("#graphicLabel1").fill("Test B");page.locator("#graphicValue1").fill("75")
            page.locator("#graphicUnit").fill("%");page.locator("#graphicEntry").fill("12")
            page.locator("#graphicEase").select_option("linear");page.locator("#clipColor").fill("#2fddbc")
            page.locator("#apply").click()
            page.wait_for_function("document.querySelector('.clip-label')?.textContent==='Original comparison'")
            c=project()["clips"][0];assert c["graphic"]["items"]==[{"label":"Test A","value":25.0},{"label":"Test B","value":75.0}]
            assert c["track"]=="Graphics" and c["graphic"]["entry_frames"]==12
            def frame_at(frame):
                page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",frame/30)
                page.wait_for_timeout(350)
                raw=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            # Convert design card points to exact preview coordinates independent of resolution.
            def xy(im,x,y):
                g=c["graphic"];scale=g["width"]*1080/760
                return (round((g["anchor_x"]*1080+x*scale)*im.width/1080),round((g["anchor_y"]*1920+y*scale)*im.height/1920))
            def similar(pixel,expected,tol=5):
                return max(abs(a-b) for a,b in zip(pixel,expected))<=tol
            accent=(47,221,188);rail=(57,50,77)
            early=frame_at(0);middle=frame_at(6);late=frame_at(12)
            # Row 1 rail y=18 in design units (height=278); fill 25% =174px.
            for im,x,expected in [(early,-310,rail),(middle,-310,accent),(middle,-220,rail),(late,-220,accent),(late,-120,rail)]:
                assert similar(im.getpixel(xy(im,x,18)),expected),(x,im.getpixel(xy(im,x,18)),expected)
            # Row 2 uses same zero baseline, 75% fill.
            assert similar(late.getpixel(xy(late,140,82)),accent)
            assert similar(late.getpixel(xy(late,220,82)),rail)
            print("PASS visible authoring controls, exact 0/half/full reveal pixels and honest shared percentage scale")
            # Split at half reveal; retained right clip must preserve animation.
            frame_at(6);page.locator("#split").click()
            page.wait_for_function("document.querySelectorAll('.clip').length===2")
            right=project()["clips"][1];assert abs(right["motion_offset"]-.2)<1e-7
            assert frame_at(6).tobytes()==middle.tobytes()
            assert frame_at(12).tobytes()==late.tobytes()
            page.locator("#undo").click();page.wait_for_function("document.querySelectorAll('.clip').length===1")
            assert frame_at(12).tobytes()==late.tobytes()
            # Stable layer ordering tested in actual Canvas with a high light card overlay.
            upper=copy.deepcopy(c);upper["id"]=uuid.uuid4().hex;upper["text"]="Foreground metric"
            upper["graphic"]={"kind":"metric","items":[{"label":"Test","value":40.0}],"subtitle":"","unit":"%","theme":"paper","anchor_x":.5,"anchor_y":.63,"width":.78,"layer":4,"entry_frames":0,"entry_ease":"linear"}
            edit({"op":"add","clip":upper});page.wait_for_function("document.querySelectorAll('.clip').length===2")
            overlay=frame_at(12)
            assert similar(overlay.getpixel(xy(overlay,-340,-100)),(251,244,231)),overlay.getpixel(xy(overlay,-340,-100))
            # Actual UI picker can select even a card obscured in the shared
            # timeline lane, then Apply a higher z-layer without using API edits.
            # Selected lower clip has timeline z-index and covers the upper
            # clip's hit area; picker must switch both directions.
            page.locator("#graphicLayerClip").select_option(upper["id"])
            assert page.locator("#clipText").input_value()=="Foreground metric"
            page.locator("#graphicLayerClip").select_option(c["id"])
            assert page.locator("#clipText").input_value()=="Original comparison"
            page.locator("#graphicLayer").fill("5");page.locator("#apply").click()
            page.wait_for_timeout(850);assert next(x for x in project()["clips"] if x["id"]==c["id"])["graphic"]["layer"]==5
            behind=frame_at(12)
            assert similar(behind.getpixel(xy(behind,-340,-100)),(21,17,43)),behind.getpixel(xy(behind,-340,-100))
            edit({"op":"remove","id":upper["id"]});page.wait_for_function("document.querySelectorAll('.clip').length===1")
            page.reload();page.wait_for_selector(f'.clip[data-id="{c["id"]}"]')
            assert frame_at(12).tobytes()==late.tobytes()
            print("PASS split continuity, undo, persistent reload, real layer ordering and metric panel")
            out=os.environ.get("EG_TEST_OUTPUT")
            if out:
                out=pathlib.Path(out);out.mkdir(parents=True,exist_ok=True)
                late.save(out/"motion-card-preview.png")
                page.locator(f'.clip[data-id="{c["id"]}"]').click();page.screenshot(path=str(out/"motion-card-inspector.png"))
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=180000)
            url=page.locator("#resultLink").get_attribute("href")
            video=data/url.lstrip("/")
            assert video.is_file(),video
            png=root/"decoded.png"
            subprocess.run(["ffmpeg","-v","error","-i",str(video),"-vf","select=eq(n\\,12)","-frames:v","1","-threads","1","-y",str(png)],check=True)
            decoded=Image.open(png).convert("RGB")
            assert decoded.size==(720,1280)
            for x,y,expected in [(-220,18,accent),(-120,18,rail),(140,82,accent),(220,82,rail)]:
                actual=decoded.getpixel(xy(decoded,x,y));assert similar(actual,expected,14),(x,y,actual,expected)
            if out:decoded.save(out/"motion-card-decoded-frame.png")
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=nb_frames","-of","json",str(video)]))
            assert int(info["streams"][0]["nb_frames"])==60
            assert not errors,errors
            print("PASS actual 60-frame 720p MP4 decode: chart pixel parity, no JS errors")
            browser.close()
        # Actual optional model planner integration; local mock provider only.
        brief="Test A: 35.5%, Test B: 75%. Original synthetic comparison."
        req("/api/generate",{"brief":brief,"provider":"freellm","duration":5})
        for _ in range(400):
            st=state()
            if not st["running"]:break
            time.sleep(.1)
        assert not st["running"] and not any(e["phase"]=="failed" for e in st["events"]),st["events"][-1]
        cards=[x for x in st["project"]["clips"] if x.get("graphic")]
        assert len(cards)==1 and cards[0]["graphic"]["items"][0]["value"]==35.5
        assert len(cards[0]["keyframes"])==6 and any(e["worker"]=="Motion" and e["target"]==cards[0]["id"] for e in st["events"])
        assert "native data card" in prompts[-1]
        rev=st["revision"];snapshot=st["project"]
        req("/api/generate",{"brief":brief,"provider":"freellm","duration":5})
        for _ in range(200):
            st=state()
            if not st["running"]:break
            time.sleep(.1)
        assert st["revision"]==rev and st["project"]==snapshot
        assert any(e["phase"]=="failed" and "not explicitly supplied" in e["message"] for e in st["events"])
        print("PASS actual directed native card with supplied numbers, six keys/cursor target; hallucinated number plan rejected atomically")
    finally:
        app.terminate();app.wait(timeout=10);gateway.shutdown()
