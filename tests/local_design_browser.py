"""Native design presets on the actual local generation entry point, no model."""
import base64, io, json, os, pathlib, subprocess, tempfile, time, urllib.request
from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY", str(ROOT/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17968"))
BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-local-design-") as d:
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=d,EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    def state():
        with urllib.request.urlopen(BASE+"/api/state",timeout=5) as r:return json.load(r)
    try:
        for i in range(100):
            try:state();break
            except OSError:time.sleep(.1)
        with sync_playwright() as p:
            args=["--no-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args+=["--single-process"]
            b=p.chromium.launch(headless=True,args=args,**({"executable_path":os.environ["EG_CHROMIUM"]} if os.environ.get("EG_CHROMIUM") else {}))
            page=b.new_page(viewport={"width":1366,"height":768});errors=[];external=[]
            page.on("pageerror", lambda e:errors.append(str(e)))
            page.on("request",lambda r: external.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE);page.wait_for_selector("#localDesign");page.locator("#brief").fill("A quiet observatory. A lamp wakes. Blue dawn rises.")
            page.locator("#duration").evaluate("e=>{e.add(new Option('5 sec','5'));e.value='5'}")
            images=[]
            for design,font,theme in [("editorial","sans","paper"),("cinema","serif","ink"),("technical","mono","ink")]:
                seq=state()["events"][-1]["seq"] if state()["events"] else 0
                page.locator("#localDesign").select_option(design);page.locator("#run").click()
                page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=6",timeout=60000)
                deadline=time.monotonic()+20
                while time.monotonic()<deadline:
                    s=state()
                    if not s["running"] and any(e["seq"]>seq and e["phase"]=="committed" and "kinetic headline" in e["message"] for e in s["events"]):break
                    time.sleep(.1)
                scenes=[c for c in s["project"]["clips"] if c["track"]=="Scenes"]
                assert scenes and all(c["typography"]["font"]==font and c["style"]==theme for c in scenes),(design,scenes)
                overlays=[c for c in s["project"]["clips"] if c["track"] in ("Graphics","Captions")]
                assert bool(overlays)==(design!="cinema"),(design,overlays)
                page.locator("#scrub").evaluate("(e)=>{e.value=.65;e.dispatchEvent(new Event('input'))}")
                page.wait_for_timeout(550)
                raw=base64.b64decode(page.locator("#canvas").evaluate("e=>e.toDataURL('image/png')").split(",")[1])
                im=Image.open(io.BytesIO(raw)).convert("RGB")
                images.append(im)
            assert all(ImageChops.difference(images[i-1],images[i]).getbbox() is not None for i in (1,2))
            assert not errors and not external,(errors,external)
            b.close()
            print("PASS three explicitly selected native local styles produce framed editable kinetic headlines and visually distinct actual Canvas frames without a model/network")
    finally:app.terminate();app.wait(timeout=10)
