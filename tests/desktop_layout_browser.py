"""Desktop-only 1024x600 layout/presence regression using genuine local API state.

Run with EG_BINARY=/path/to/built/edit-genjutsu. EG_FRONTEND_OVERLAY=1 serves
this checkout's app.js/style.css via browser route interception for development
against a previously built service; default tests the embedded production UI.
No external model, accounts, or personal media are used.
"""
import json, os, pathlib, subprocess, tempfile, time, urllib.request
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17903"));BASE=f"http://127.0.0.1:{PORT}"
binary=pathlib.Path(os.environ.get("EG_TEST_BINARY",os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu"))))
sizes=[(1366,768),(1280,720),(1024,600)]
selectors=["#run","#refine","#stop","#export","#newProject","#projectPicker","#timelineZoom","#timelineFit","#timelineSnap","#previewPlay","#scrub",".assets label.small-btn","#findWebMedia"]
with tempfile.TemporaryDirectory(prefix="eg-desktop-layout-") as temp:
    tmp=pathlib.Path(temp);video=tmp/"desktop-marker.webm";tone=tmp/"technical-tone.wav"
    subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","testsrc2=s=320x180:r=30:d=1","-c:v","libvpx","-threads","1","-deadline","realtime",str(video)],check=True)
    subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","sine=frequency=440:duration=1","-af","volume=0.05",str(tone)],check=True)
    app=subprocess.Popen([str(binary)],env=dict(os.environ,EG_DATA=str(tmp/"data"),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=5))
    try:
        for _ in range(100):
            try:state();break
            except OSError:time.sleep(.1)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1366,"height":768})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            overlay=os.environ.get("EG_FRONTEND_OVERLAY")=="1"
            if overlay:
                for filename,ctype in [("app.js","application/javascript"),("style.css","text/css")]:
                    page.route(BASE+"/"+filename, lambda route,request,f=filename,t=ctype:route.fulfill(path=str(ROOT/"web"/f),content_type=t))
            page.goto(BASE);page.wait_for_function("document.querySelector('#projectPicker').value.length===32")
            out=os.environ.get("EG_TEST_OUTPUT")
            if out:pathlib.Path(out).mkdir(parents=True,exist_ok=True)
            def inspect(width,height,phase,extra=()):
                page.set_viewport_size({"width":width,"height":height})
                page.evaluate("window.scrollTo(0,0)");page.wait_for_timeout(220)
                result=page.evaluate("""sels=>Object.fromEntries(sels.map(sel=>{
                    const e=document.querySelector(sel);if(!e)return [sel,{missing:true}];
                    const r=e.getBoundingClientRect(),x=r.left+r.width/2,y=r.top+r.height/2,h=document.elementFromPoint(x,y);
                    return [sel,{hit:!!h&&(h===e||e.contains(h)),point:h?.id||h?.className||h?.tagName||null,r:[r.left,r.top,r.width,r.height]}];
                }))""",selectors+list(extra))
                bad={sel:v for sel,v in result.items() if not v.get("hit")}
                if out:
                    name=f"{width}x{height}-{phase}";page.screenshot(path=str(pathlib.Path(out)/(name+".png")));(pathlib.Path(out)/(name+".json")).write_text(json.dumps(result,indent=2))
                assert not bad,(width,height,phase,bad)
                # A compact desktop can scroll down to every timeline lane; no underlying
                # overlapping workspace row, yet its primary actions are visible at top.
                if height==600:
                    metrics=page.evaluate("""()=>({workspace:document.querySelector('.workspace').getBoundingClientRect().bottom,timeline:document.querySelector('.timeline').getBoundingClientRect().top,pageH:document.scrollingElement.scrollHeight,viewport:innerHeight})""")
                    assert metrics["workspace"]<=metrics["timeline"]+.5,metrics
                    assert metrics["pageH"]>metrics["viewport"],metrics
                print(f"PASS {width}x{height} {phase}: {len(result)} actual controls hit",flush=True)
            for w,h in sizes:inspect(w,h,"empty")
            page.set_viewport_size({"width":1366,"height":768})
            page.locator("#import").set_input_files([str(video),str(tone)])
            page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===2 && !document.querySelector('#audioRolesButton').hidden && !document.querySelector('#videoProxyPanel').hidden")
            assert page.locator("#workCount").text_content()=="0 / 9"
            assert page.locator(".worker.active").count()==0
            page.locator("#videoProxyPanel summary").click()
            page.wait_for_function("document.querySelector('#videoProxyPanel').open && !document.querySelector('#proxyMake').disabled")
            for w,h in sizes:inspect(w,h,"loaded",("#audioRolesButton","#proxyAsset","#proxyMake","#proxyUse"))
            page.set_viewport_size({"width":1024,"height":600})
            # Confirm actual clickable controls and the manual/worker distinction.
            page.locator("#assetGrid .asset-card").first.click()
            page.wait_for_function("document.querySelectorAll('.clip').length>=1 && !document.querySelector('#run').disabled")
            assert page.locator("#workCount").text_content()=="0 / 9"
            assert page.locator(".worker.active").count()==0
            assert not page.locator("#refine").is_disabled()
            inspect(1024,600,"manual",("#audioRolesButton","#proxyAsset","#proxyMake","#proxyUse"))
            # More than the header's center: actual dialogs and chooser must
            # remain clickable when an expanded inspection causes asset scrolling.
            for w,h in sizes:
                page.set_viewport_size({"width":w,"height":h})
                page.evaluate("window.scrollTo(0,0); document.querySelector('.assets').scrollTop=0")
                page.locator("#visualInspectionPanel summary").scroll_into_view_if_needed()
                page.locator("#visualInspectionPanel summary").click()
                page.evaluate("document.querySelector('.assets').scrollTop=document.querySelector('.assets').scrollHeight")
                page.wait_for_timeout(150)
                for sel in [".assets label.small-btn","#audioRolesButton","#findWebMedia"]:
                    assert page.locator(sel).evaluate("""e=>{const r=e.getBoundingClientRect(),h=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return !!h&&(e===h||e.contains(h))}"""),(w,h,sel)
                page.locator("#findWebMedia").click()
                assert page.locator("#webSourceDialog").evaluate("e=>e.open")
                page.locator("#sourceClose").click()
                page.locator("#audioRolesButton").click()
                assert page.locator("#audioRolesDialog").evaluate("e=>e.open")
                page.locator("#audioRolesDialog button.primary").click()
                # Real native chooser through the visible Import label, no
                # synthetic file-selection bypass. Cancel without extra media.
                with page.expect_file_chooser() as chooser:
                    page.locator(".assets label.small-btn").click()
                chooser.value.set_files([])
                page.evaluate("document.querySelector('.assets').scrollTop=0")
                page.locator("#visualInspectionPanel summary").scroll_into_view_if_needed()
                page.locator("#visualInspectionPanel summary").click()
                page.evaluate("document.querySelector('.assets').scrollTop=0")
                print(f"PASS {w}x{h} scrolled tool panel: real web/audio dialogs and import chooser",flush=True)
            page.set_viewport_size({"width":1024,"height":600})
            page.evaluate("window.scrollTo(0,0);document.querySelector('.assets').scrollTop=0")
            page.locator("#videoProxyPanel summary").click()
            page.locator("#brief").fill("Desktop clearance. Accessible controls. A clean preview.")
            page.locator("#duration").select_option("15")
            page.locator("#run").click()
            page.wait_for_function("Number(document.querySelector('#workCount').textContent.split('/')[0])>0",timeout=30000)
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelector('#workCount').textContent==='0 / 9'",timeout=30000)
            assert not errors,errors
            print("PASS manual imports and edits remain 0/9; real generation active then 0/9 complete; no JavaScript errors",flush=True)
            if overlay:print("Development overlay used patched checkout app.js/style.css; rerun against rebuilt package for production verification",flush=True)
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
