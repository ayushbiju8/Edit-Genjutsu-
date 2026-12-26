"""Exercise real desktop timeline navigation and frame edits against the built service.

EG_BINARY can point at the integrated release. Uses the local rule planner, original
shape templates only, an isolated temporary project, no external accounts.
"""
import json, math, os, pathlib, subprocess, tempfile, time, urllib.request
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17895"));BASE=f"http://127.0.0.1:{PORT}"
binary=pathlib.Path(os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu")))
with tempfile.TemporaryDirectory(prefix="eg-timeline-v06-") as tmp:
    app=subprocess.Popen([str(binary)],env=dict(os.environ,EG_DATA=tmp,EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=3))
    try:
        for _ in range(100):
            try:state();break
            except OSError:time.sleep(.1)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#ruler span")
            page.wait_for_function("document.querySelector('#trackArea').style.width!==''")
            fit=page.locator("#trackArea").bounding_box()["width"]
            page.locator("#timelineZoomIn").click();page.locator("#timelineZoomIn").click()
            assert abs(page.locator("#trackArea").bounding_box()["width"]/fit-2)<.04
            assert page.locator("#timelineZoomValue").text_content()=="200%"
            assert page.locator("#timelineScroll").evaluate("el=>el.scrollWidth>el.clientWidth")
            # Record target-aware cursor destinations while zoomed auto-follow scrolls.
            page.evaluate("""() => {
              window.zoomPresence=[];
              window.zoomPresenceTimer=setInterval(()=>{
                const scroll=document.querySelector('#timelineScroll'),panel=document.querySelector('#timelineCursors').getBoundingClientRect(),v=scroll.getBoundingClientRect(),labels=document.querySelector('#trackLabels').getBoundingClientRect();
                for(const c of document.querySelectorAll('#timelineCursors .agent-cursor[data-visible="true"]')){
                  const clip=[...document.querySelectorAll('#tracks .clip')].find(x=>x.dataset.id===c.dataset.target);if(!clip)continue;
                  const r=clip.getBoundingClientRect(),x=Number(c.dataset.x)+panel.left,y=Number(c.dataset.y)+panel.top;
                  window.zoomPresence.push({seq:Number(c.dataset.seq),worker:c.dataset.worker,target:c.dataset.target,scroll:scroll.scrollLeft,inside:x>=Math.max(r.left,v.left,labels.right)-1&&x<=Math.min(r.right,v.right)+1&&y>=Math.max(r.top,v.top)-1&&y<=Math.min(r.bottom,v.bottom)+1,painted:Number(getComputedStyle(c).opacity)>.65});
                }
              },50);
            }""")
            page.locator("#duration").select_option("15")
            page.locator("#brief").fill("A precise opening. Shapes make the point. A useful change. Finish with clarity.")
            page.locator("#run").click()
            page.wait_for_function("document.querySelector('#run').disabled")
            out=os.environ.get("EG_TEST_OUTPUT")
            if out:
                pathlib.Path(out).mkdir(parents=True,exist_ok=True)
                page.wait_for_function("""() => document.querySelector('#timelineScroll').scrollLeft>30 && [...document.querySelectorAll('#timelineCursors .agent-cursor[data-visible="true"]')].some(e=>Number(getComputedStyle(e).opacity)>.65)""",timeout=30000)
                page.screenshot(path=str(pathlib.Path(out)/"zoomed_workers.png"))
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=12",timeout=30000)
            snap=state();p=snap["project"];fps=p["fps"];total=round(p["duration"]*fps)
            assert total==450
            samples=page.evaluate("window.zoomPresence");page.evaluate("clearInterval(window.zoomPresenceTimer)")
            ev={e["seq"]:e for e in snap["events"] if e["phase"]=="committed" and e.get("target")}
            assert samples and any(x["scroll"]>30 and x["painted"] for x in samples),"zoomed follow never revealed a real worker target"
            assert all((ev[x["seq"]]["worker"],ev[x["seq"]]["target"])==(x["worker"],x["target"]) for x in samples)
            assert all(x["inside"] for x in samples),"presence escaped the real visible clip bounds"
            # With workers finished, scroll recent targets by real viewport geometry.
            # Unchanged committed targets must re-anchor instantly, never animate a fake edit.
            stationary=page.evaluate("""async()=>{
              const scroll=document.querySelector('#timelineScroll');
              const cursors=()=>[...document.querySelectorAll('#timelineCursors .agent-cursor[data-visible="true"]')];
              const before=new Map(cursors().map(e=>[e.dataset.worker,e.dataset.seq]));
              const old=scroll.scrollLeft,max=scroll.scrollWidth-scroll.clientWidth;
              scroll.scrollLeft=old>30?old-22:Math.min(max,old+22);
              await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
              return cursors().filter(e=>before.get(e.dataset.worker)===e.dataset.seq).map(e=>{
                const m=new DOMMatrix(getComputedStyle(e).transform);return Math.abs(m.m41-Number(e.dataset.x))<1&&Math.abs(m.m42-Number(e.dataset.y))<1;
              });
            }""")
            assert stationary and all(stationary),"a geometry-only scroll animated a recent unchanged target"
            # The scrolled ruler maps actual world pixels to frame indices.
            def seek_frame(frame):
                page.locator("#timelineScroll").evaluate("(el,f)=>{const a=document.querySelector('#trackArea');el.scrollLeft=Math.max(0, f/450*a.clientWidth-el.clientWidth/2)}",frame)
                page.wait_for_timeout(100)
                a=page.locator("#trackArea").bounding_box();r=page.locator("#ruler").bounding_box()
                x=a["x"]+a["width"]*frame/total
                page.mouse.click(x,r["y"]+10)
                actual=round(float(page.locator("#scrub").input_value())*fps)
                assert actual==frame,(frame,actual)
                return x
            anchor=seek_frame(187)
            assert page.locator("#followWorkers").get_attribute("aria-pressed")=="false"
            before=page.locator("#trackArea").bounding_box()
            frame_before=(anchor-before["x"])/before["width"]*total
            page.mouse.move(anchor,page.locator("#ruler").bounding_box()["y"]+8)
            page.keyboard.down("Control");page.mouse.wheel(0,-100);page.keyboard.up("Control")
            page.wait_for_function("document.querySelector('#timelineZoom').value==='3'")
            after=page.locator("#trackArea").bounding_box();frame_after=(anchor-after["x"])/after["width"]*total
            assert abs(frame_before-frame_after)<1.1,(frame_before,frame_after)
            page.keyboard.press("Shift+ArrowRight");assert round(float(page.locator("#scrub").input_value())*fps)==197
            page.keyboard.press("End");assert round(float(page.locator("#scrub").input_value())*fps)==449
            page.keyboard.press("Home");assert round(float(page.locator("#scrub").input_value())*fps)==0
            # Fit restores one visible time surface; zoom 2x for precise edits.
            page.locator("#timelineFit").click();assert page.locator("#timelineZoomValue").text_content()=="100%"
            page.locator("#timelineZoomIn").click();page.locator("#timelineZoomIn").click()
            page.locator("#timelineScroll").evaluate("el=>el.scrollLeft=0")
            page.locator("#timelineSnap").click();assert page.locator("#timelineSnap").get_attribute("aria-pressed")=="false"
            media=sorted([c for c in p["clips"] if c["track"]=="Media"],key=lambda c:c["start"])[0]
            cid=media["id"];sel=page.locator(f'.clip[data-id="{cid}"]')
            def get_clip(id=cid):return next((c for c in state()["project"]["clips"] if c["id"]==id),None)
            def await_clip(predicate,id=cid):
                for _ in range(70):
                    c=get_clip(id)
                    if predicate(c):
                        page.wait_for_function("!document.querySelector('#run').disabled")
                        return c
                    time.sleep(.05)
                raise AssertionError(get_clip(id))
            def ppframe():return page.locator("#trackArea").bounding_box()["width"]/total
            def drag_from(x,y,delta,check_guide=False):
                page.mouse.move(x,y);page.mouse.down();page.mouse.move(x+delta,y,steps=8)
                if check_guide:page.wait_for_function("!document.querySelector('#snapGuide').hidden",timeout=5000)
                page.mouse.up()
                page.wait_for_function("!document.querySelector('#run').disabled")
            r=sel.bounding_box();start0=round(media["start"]*fps);end0=round((media["start"]+media["duration"])*fps)
            drag_from(r["x"]+r["width"]*.3,r["y"]+6,12*ppframe())
            moved=await_clip(lambda c:c and round(c["start"]*fps)==start0+12)
            assert round(moved["duration"]*fps)==end0-start0
            # Trim the inward left edge by exactly five frames, preserving end.
            r=sel.locator(".trim-edge.left").bounding_box()
            drag_from(r["x"]+2,r["y"]+5,5*ppframe())
            trimmed=await_clip(lambda c:c and round(c["start"]*fps)==start0+17)
            assert round((trimmed["start"]+trimmed["duration"])*fps)==end0+12
            # Switch the magnet on and move close to an actual scene boundary.
            page.locator("#timelineSnap").click()
            boundary=round(sorted([c for c in p["clips"] if c["track"]=="Scenes"],key=lambda c:c["start"])[1]["start"]*fps)
            r=sel.bounding_box();delta=(boundary-(start0+17))*ppframe()+3
            drag_from(r["x"]+min(25,r["width"]*.2),r["y"]+5,delta,True)
            snapped=await_clip(lambda c:c and round(c["start"]*fps)==boundary)
            assert round(snapped["duration"]*fps)==round(trimmed["duration"]*fps)
            # Keyboard delete, undo and redo all change the authoritative timeline.
            page.keyboard.press("Delete");await_clip(lambda c:c is None)
            page.keyboard.press("Control+z");await_clip(lambda c:c is not None)
            page.keyboard.press("Control+Shift+z");await_clip(lambda c:c is None)
            page.keyboard.press("Control+z");await_clip(lambda c:c is not None)
            page.keyboard.press("Control+y");await_clip(lambda c:c is None)
            page.keyboard.press("Control+z");await_clip(lambda c:c is not None)
            if out:page.screenshot(path=str(pathlib.Path(out)/"zoomed_timeline.png"))
            # Reload reconstructs persisted edits with fit zoom, no replay of worker history.
            page.reload();page.wait_for_selector(".clip");page.wait_for_timeout(500)
            assert page.locator("#timelineZoomValue").text_content()=="100%"
            assert page.locator('.agent-cursor[data-visible="true"]').count()==0
            assert not errors,errors
            print(f"PASS: 1–16x navigation model, actual 2x world scroll/zoom anchor, exact 187→197→449→0 frame navigation, +12 frame move, +5 inward trim, magnetic boundary {boundary}, delete/undo/redo, {len(samples)} real cursor samples while zoomed, no JS errors or historical replay")
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
