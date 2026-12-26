"""Exact integrated app: portrait/diagram compositing and scheduled QA signature."""
import base64,copy,io,json,os,pathlib,subprocess,tempfile,time,urllib.request
from PIL import Image
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ["EG_TEST_BINARY"];PORT=int(os.environ.get("EG_TEST_PORT","17974"));BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-diagram-coexist-") as tmp:
    root=pathlib.Path(tmp);data=root/"data"
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    try:
        def get(path):
            with urllib.request.urlopen(BASE+path,timeout=5) as r:return json.load(r)
        for _ in range(100):
            try:s=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise AssertionError("service unavailable")
        pid=get("/api/state")["project_id"]
        def project():return get("/api/state")["project"]
        def edit(command):
            with urllib.request.urlopen(urllib.request.Request(BASE+"/api/edit",json.dumps({"revision":project()["revision"],"command":command}).encode(),{"Content-Type":"application/json","X-EG-Token":s["token"],"X-EG-Project":pid}),timeout=10) as r:return json.load(r)
        edit({"op":"reset","title":"Mixed graphic layers","duration":3,"brief":"Synthetic data / diagram"})
        for i in range(3):
            edit({"op":"add","clip":{"id":f"scene{i}","track":"Scenes","start":i,"duration":1,"text":"Synthetic scene","presentation":"clean","style":"ink","motion":"none"}})
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            b=pw.chromium.launch(headless=True,args=args,**({"executable_path":os.environ["EG_CHROMIUM"]} if os.environ.get("EG_CHROMIUM") else {}))
            page=b.new_page(viewport={"width":1440,"height":900});errors=[];external=[]
            page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:external.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator(".asset-card").filter(has_text="Portrait columns").click()
            page.wait_for_selector("#motionCard:not([hidden])")
            assert page.locator("#graphicLayout").input_value()=="portrait_columns"
            assert page.locator("#diagramPanel").evaluate("e=>e.hidden")
            page.locator("#graphicLayer").fill("-2");page.locator("#graphicEntry").fill("0");page.locator("#apply").click()
            page.wait_for_timeout(750)
            card=next(c for c in project()["clips"] if c.get("graphic"));assert card["graphic"]["layer"]==-2
            for i in range(3):
                x=.18 if i==2 else .38
                d={"layer":3,"primitives":[{"kind":"rect","x":x,"y":.43,"x2":x+.24,"y2":.57,"fill":"#44cc88","stroke":"none","stroke_width":2,"text":"","font_size":42,"opacity":1,"enter_frame":0,"enter_frames":0},{"kind":"label","x":x+.01,"y":.44,"x2":x+.23,"y2":.56,"fill":"#142622","stroke":"none","stroke_width":2,"text":["ALPHA","BETA","GAMMA"][i],"font_size":36,"opacity":1,"enter_frame":0,"enter_frames":0}]}
                edit({"op":"add","clip":{"id":f"diagram{i}","track":"Graphics","start":i,"duration":1,"text":"Original diagram","motion":"none","diagram":d}})
            page.wait_for_function("document.querySelectorAll('.clip').length===7")
            page.locator("#graphicLayerClip").select_option("diagram0")
            assert page.locator("#diagramPanel").is_visible() and page.locator("#motionCard").evaluate("e=>e.hidden")
            page.locator("#graphicLayerClip").select_option(card["id"])
            assert page.locator("#motionCard").is_visible() and page.locator("#diagramPanel").evaluate("e=>e.hidden")
            def frame(n):
                page.locator("#scrub").evaluate("(e,t)=>{e.value=t;e.dispatchEvent(new Event('input'))}",n/30);page.wait_for_timeout(450)
                raw=base64.b64decode(page.locator("#canvas").evaluate("e=>e.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            def point(im,x,y):return im.getpixel((int(im.width*x),int(im.height*y)))
            def near(a,b,tol=10):return max(abs(x-y) for x,y in zip(a,b))<=tol
            green=(68,204,136)
            front=frame(14);assert near(point(front,.40,.45),green),point(front,.40,.45)
            page.locator("#graphicLayer").fill("5");page.locator("#apply").click();page.wait_for_timeout(700)
            covered=frame(14);assert not near(point(covered,.40,.45),green),point(covered,.40,.45)
            page.locator("#undo").click();page.wait_for_timeout(700);assert frame(14).tobytes()==front.tobytes()
            assert near(point(frame(44),.40,.45),green)
            assert near(point(frame(74),.20,.45),green)
            page.locator("#exportQuality").select_option("720p")
            with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=180000) as res:
                page.locator("#export").click()
            result=res.value.json();assert res.value.ok,result
            m=result["creative_review"]["metrics"]
            assert m["scene_midpoints"]==3 and m["distinct_midpoint_compositions"]==2 and m["distinct_base_imports"]==0,m
            page.wait_for_function("!document.querySelector('#resultLink').hidden")
            page.locator("#creativeReview summary").click();assert "2/3 midpoint samples" in page.locator("#creativeReview").text_content()
            video=data/result["url"].lstrip("/");assert result["frames"]==90 and video.is_file()
            png=root/"decoded.png";subprocess.run(["ffmpeg","-v","error","-i",str(video),"-vf","select=eq(n\\,14)","-frames:v","1","-threads","1","-y",str(png)],check=True)
            im=Image.open(png).convert("RGB");assert near(point(im,.40,.45),green,17),point(im,.40,.45)
            assert not errors and not external,(errors,external)
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True);im.save(out/"diagram-portrait-decoded.png")
            print("PASS actual overlapping portrait/diagram UI picker and z-order, undo, 90-frame export decoded pixels, creative signature 2/3 for geometry vs renamed text, zero imported base sources, no browser/external errors",flush=True)
            b.close()
    finally:app.terminate();app.wait(10)
