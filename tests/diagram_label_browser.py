"""Measured diagram label bounds, actual strict browser export and recovery.
Set EG_TEST_SOURCE_OVERRIDE=1 for explicit test-only local JS interception on
an existing compatible native binary; final release tests leave it unset.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
from PIL import Image
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17973"));BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-diagram-legibility-") as tmp:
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
        edit({"op":"reset","title":"Label legibility","duration":1,"brief":"Synthetic label test"})
        edit({"op":"add","clip":{"id":"scene","track":"Scenes","start":0,"duration":1,"text":"Test","presentation":"clean","motion":"none","style":"ink"}})
        p={"kind":"label","x":.48,"y":.44,"x2":.52,"y2":.56,"fill":"#ffffff","stroke":"none","stroke_width":2,"text":"LONG LABEL FIT TEST","font_size":40,"opacity":1,"enter_frame":0,"enter_frames":0}
        invisible=dict(p,opacity=0,font_size=24)
        edit({"op":"add","clip":{"id":"diagram","track":"Graphics","start":0,"duration":1,"text":"Label fixture","motion":"none","diagram":{"layer":0,"primitives":[p,invisible]}}})
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            b=pw.chromium.launch(headless=True,args=args,**({"executable_path":os.environ["EG_CHROMIUM"]} if os.environ.get("EG_CHROMIUM") else {}))
            page=b.new_page(viewport={"width":1440,"height":900});errors=[];external=[]
            page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:external.append(r.url) if not r.url.startswith(BASE) else None)
            if os.environ.get("EG_TEST_SOURCE_OVERRIDE"):
                for path in ("app.js","diagram.mjs"):
                    page.route(BASE+"/"+path,lambda route,request,path=path:route.fulfill(path=str(ROOT/"web"/path),content_type="application/javascript"))
                print("Test-only isolated JS override on compatible native backend",flush=True)
            page.goto(BASE);page.wait_for_selector('.clip[data-id="diagram"]')
            page.locator('.clip[data-id="diagram"]').click()
            hint=page.locator("#diagramLegibility")
            page.wait_for_function("document.querySelector('#diagramLegibility').textContent.includes('below 28')")
            page.locator("#exportQuality").select_option("720p")
            def refusal():
                page.locator("#export").click()
                page.wait_for_function("!document.querySelector('#export').disabled && document.querySelector('#exportProgress').textContent.includes('below 28 logical px')",timeout=60000)
                assert "Diagram label 1" in page.locator("#exportProgress").text_content()
                assert page.locator("#resultLink").is_hidden()
            refusal()
            # Widen, shorten and use a nominal font <28 that is legitimately
            # large enough after whole-clip scale. Ignore hidden second label.
            page.locator("#diagram_x").fill(".2");page.locator("#diagram_x2").fill(".8");page.locator("#diagram_text").fill("Readable label")
            page.locator("#diagram_font_size").fill("24");page.locator("#clipScale").fill("1.5")
            page.locator("#apply").click()
            page.wait_for_function("document.querySelector('#diagramLegibility').textContent.includes('36.0 logical px')")
            c=next(x for x in project()["clips"] if x["id"]=="diagram")
            assert c["diagram"]["primitives"][0]["font_size"]==24 and c["scale"]==1.5
            # Height/nominal size alone isn't sufficient: an actual scale key
            # at frame 20 should trigger a visible warning and strict refusal.
            page.locator("#kfProperty").select_option("scale")
            page.locator("#kfFrame").fill("20");page.locator("#kfFrame").press("Tab");page.locator("#kfValue").fill(".3");page.locator("#kfSet").click()
            page.wait_for_function("document.querySelector('#diagramLegibility').textContent.includes('below 28')")
            refusal()
            page.locator("#undo").click()
            page.wait_for_function("document.querySelector('#diagramLegibility').textContent.includes('36.0 logical px')")
            with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=180000) as res:
                page.locator("#export").click()
            result=res.value.json();assert res.value.ok,result
            page.wait_for_selector("#resultLink:not([hidden])")
            video=data/result["url"].lstrip("/");assert video.is_file() and result["frames"]==30
            png=root/"label.png"
            subprocess.run(["ffmpeg","-v","error","-i",str(video),"-vf","select=eq(n\\,10)","-frames:v","1","-threads","1","-y",str(png)],check=True)
            im=Image.open(png).convert("RGB");assert im.size==(720,1280)
            # Visible actual label: substantial bright text in center, not blank.
            crop=im.crop((200,590,520,690));assert sum(max(rgb)-min(rgb)<30 and min(rgb)>170 for rgb in crop.getdata())>120
            assert not errors and not external,(errors,external)
            print("PASS measured narrow width and animated scale refused; widened 24px nominal at 1.5× accepted (36 logical px), hidden undersized label ignored; decoded 30-frame MP4 has readable text, no JS/network errors",flush=True)
            b.close()
    finally:app.terminate();app.wait(10)
