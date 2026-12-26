"""Actual UI source inspection and resulting editable local fit decision."""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
from PIL import Image
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1];BASE="http://127.0.0.1:17896"
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
with tempfile.TemporaryDirectory(prefix="eg-visual-browser-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";wide=root/"wide.png"
    Image.new("RGB",(800,200),(220,35,65)).save(wide)
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT="17896"),stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=2))
    try:
        for _ in range(100):
            try:state();break
            except OSError:time.sleep(.1)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1280,"height":720})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files(str(wide))
            page.wait_for_function("!document.querySelector('#visualInspectionPanel').hidden",timeout=15000)
            a=state()["project"]["assets"][0]
            page.locator("#visualInspectionPanel summary").click()
            page.locator("#visualAsset").select_option(a["id"]);page.locator("#visualAnalyze").click()
            page.wait_for_function("!document.querySelector('#visualResult').hidden",timeout=40000)
            assert "800×200" in page.locator(".visual-dimensions").text_content()
            assert "contain" in page.locator(".visual-fit").text_content()
            assert "1/1" in page.locator("#visualStatus").text_content()
            page.locator("#visualAnalyze").click();page.wait_for_function("document.querySelector('#visualStatus').textContent.includes('cached')",timeout=10000)
            page.locator("#duration").evaluate("el=>{if(![...el.options].some(o=>o.value==='5'))el.add(new Option('5 sec','5'));el.value='5'}")
            page.locator("#brief").fill("Original artwork. A second beat. Finish.")
            page.locator("#provider").select_option("local");page.locator("#run").click()
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=12",timeout=30000)
            snap=state();assert all(c["effects"]["fit"]=="contain" for c in snap["project"]["clips"] if c["track"]=="Media")
            assert any(e["worker"]=="Assets" and "local source inspection" in e["message"] for e in snap["events"])
            assert not errors,errors
            screenshot=os.environ.get("EG_TEST_OUTPUT")
            if screenshot:
                out=pathlib.Path(screenshot);out.mkdir(parents=True,exist_ok=True)
                page.locator("#visualInspectionPanel").scroll_into_view_if_needed();page.screenshot(path=str(out/"visual-inspector.png"))
            print("PASS: real UI visual inspection, cache, editable local contain decisions and genuine Assets event")
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
