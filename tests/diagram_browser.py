"""Native diagram authoring on real installed binary using original geometry."""
import base64,copy,io,json,os,pathlib,subprocess,tempfile,time,urllib.request,urllib.error
from PIL import Image
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17975"));BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-diagram-") as tmp:
    root=pathlib.Path(tmp);data=root/"data"
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    try:
        def get(path):
            with urllib.request.urlopen(BASE+path,timeout=8) as r:return json.load(r)
        for _ in range(100):
            try:s=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise AssertionError("service unavailable")
        pid=get("/api/state")["project_id"]
        def project():return get("/api/state")["project"]
        def edit(command):
            with urllib.request.urlopen(urllib.request.Request(BASE+"/api/edit",json.dumps({"revision":project()["revision"],"command":command}).encode(),{"Content-Type":"application/json","X-EG-Token":s["token"],"X-EG-Project":pid}),timeout=10) as r:return json.load(r)
        edit({"op":"reset","title":"Original signal flow","duration":2,"brief":"Original diagram"})
        edit({"op":"add","clip":{"id":"clean-background","track":"Scenes","start":0,"duration":2,"text":"Signal flow","presentation":"clean","style":"ink","color":"#83e6d1","motion":"none"}})
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            b=pw.chromium.launch(headless=True,args=args,**({"executable_path":os.environ["EG_CHROMIUM"]} if os.environ.get("EG_CHROMIUM") else {}))
            page=b.new_page(viewport={"width":1440,"height":900});errors=[];external=[]
            page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:external.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator(".asset-card").filter(has_text="Diagram").click();page.wait_for_selector("#diagramPanel:not([hidden])")
            def diagram_clip():return next(c for c in project()["clips"] if c.get("diagram"))
            c=diagram_clip();cid=c["id"]
            assert len(c["diagram"]["primitives"])==11
            assert page.locator("#typographyPanel").evaluate("e=>e.hidden")
            # Actual multi-primitive inspector edit before one Apply.
            page.locator("#diagramPrimitive").select_option("1")
            page.locator("#diagram_text").fill("NATIVE SIGNAL PATH")
            page.locator("#diagramPrimitive").select_option("7")
            page.locator("#diagram_fill").fill("#36854e")
            page.locator("#diagramAdd").click()
            page.locator("#diagram_kind").select_option("ellipse")
            for key,value in {"x":.8,"y":.71,"x2":.87,"y2":.75,"fill":"#dbe788","enter_frames":0}.items():page.locator("#diagram_"+key).fill(str(value))
            page.locator("#diagramLayer").fill("3")
            page.locator("#clipText").fill("Edited native signal")
            page.locator("#apply").click()
            page.wait_for_function("Array.from(document.querySelectorAll('.clip-label')).some(e=>e.textContent==='Edited native signal')")
            c=diagram_clip();d=c["diagram"]
            assert d["layer"]==3 and len(d["primitives"])==12 and d["primitives"][1]["text"]=="NATIVE SIGNAL PATH"
            assert d["primitives"][7]["fill"]=="#36854e" and d["primitives"][-1]["kind"]=="ellipse"
            def frame(n):
                page.locator("#scrub").evaluate("(e,t)=>{e.value=t;e.dispatchEvent(new Event('input'))}",n/30)
                page.wait_for_timeout(450)
                raw=base64.b64decode(page.locator("#canvas").evaluate("e=>e.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            def point(im,x,y):return im.getpixel((round(im.width*x),round(im.height*y)))
            def near(actual,expected,tol=8):return max(abs(a-b) for a,b in zip(actual,expected))<=tol
            early=frame(0);late=frame(48)
            # Center of the second process node away from text, new ellipse.
            for x,y,color in [(.24,.535,(54,133,78)),(.835,.73,(219,231,136)),(.50,.48,(131,230,209))]:
                assert near(point(late,x,y),color),(x,y,point(late,x,y),color)
            assert not near(point(early,.24,.535),(54,133,78))
            frame(22);page.locator("#split").click();page.wait_for_function("document.querySelectorAll('.clip').length===3")
            assert frame(48).tobytes()==late.tobytes()
            page.locator("#undo").click();page.wait_for_function("document.querySelectorAll('.clip').length===2")
            assert frame(48).tobytes()==late.tobytes()
            # Invalid payload must not mutate current revision or persisted project.
            old=project();bad=copy.deepcopy(c);bad["diagram"]["primitives"][0]["fill"]="url(https://invalid.example/)"
            try:edit({"op":"update","clip":bad});raise AssertionError("invalid diagram was accepted")
            except urllib.error.HTTPError as e:assert e.code==400,e.code
            assert project()==old
            page.reload();page.wait_for_selector(f'.clip[data-id="{cid}"]')
            assert frame(48).tobytes()==late.tobytes()
            # Actual clip keyframe editing; a 90 logical-pixel translation
            # moves a normalized center by 90/1080 in the preview.
            page.locator(f'.clip[data-id="{cid}"]').click()
            page.locator("#kfProperty").select_option("x")
            page.locator("#kfFrame").fill("48");page.locator("#kfFrame").press("Tab");page.locator("#kfValue").fill("90");page.locator("#kfSet").click()
            page.wait_for_timeout(700)
            assert any(k["property"]=="x" and k["value"]==90 for k in diagram_clip()["keyframes"])
            moved=frame(48);assert near(point(moved,.24+90/1080,.535),(54,133,78))
            page.locator("#undo").click();page.wait_for_timeout(700);assert frame(48).tobytes()==late.tobytes()
            print("PASS actual native primitive selection, edits, addition, layering, validated save, keyframe transform, split continuity and reload",flush=True)
            out=os.environ.get("EG_TEST_OUTPUT")
            if out:
                out=pathlib.Path(out);out.mkdir(parents=True,exist_ok=True);late.save(out/"native-diagram-preview.png")
                page.locator(f'.clip[data-id="{cid}"]').click();page.locator("#diagramPanel").scroll_into_view_if_needed();page.screenshot(path=str(out/"native-diagram-inspector.png"))
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=180000)
            video=data/page.locator("#resultLink").get_attribute("href").lstrip("/")
            assert video.is_file()
            png=root/"decoded.png"
            subprocess.run(["ffmpeg","-v","error","-i",str(video),"-vf","select=eq(n\\,48)","-frames:v","1","-threads","1","-y",str(png)],check=True)
            im=Image.open(png).convert("RGB");assert im.size==(720,1280)
            for x,y,color in [(.24,.535,(54,133,78)),(.835,.73,(219,231,136)),(.50,.48,(131,230,209))]:
                assert near(point(im,x,y),color,18),(x,y,point(im,x,y),color)
            if out:im.save(out/"native-diagram-decoded.png")
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=nb_frames","-of","json",str(video)]))
            assert int(info["streams"][0]["nb_frames"])==60 and not errors and not external,(errors,external)
            print("PASS strict actual 60-frame 720p encoding, decoded native diagram colors, zero browser/network errors",flush=True);b.close()
    finally:app.terminate();app.wait(10)
