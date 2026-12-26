"""Exercise actual refinement dialog and one-step history in Chromium."""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BASE="http://127.0.0.1:17891"
with tempfile.TemporaryDirectory(prefix="eg-revise-ui-") as temp:
    env=dict(os.environ,EG_DATA=temp,EG_PORT="17891")
    binary=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
    app=subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state"))
    try:
        for _ in range(100):
            try:state();break
            except OSError:time.sleep(.05)
        with sync_playwright() as pw:
            opt={"headless":True,"args":["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]}
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):opt["args"].append("--single-process")
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda x:errors.append(str(x)))
            page.goto(BASE);page.wait_for_function("document.querySelector('#projectPicker').value.length===32")
            page.locator("#addText").click()
            page.wait_for_function("document.querySelectorAll('.clip').length===1 && !document.querySelector('#refine').disabled")
            before=state()["project"];clip=page.locator(".clip").first;clip.click()
            page.locator("#refine").click();page.locator("#revisionBrief").fill("Use pop motion")
            page.locator("#revisionSelected").check();page.locator("#revisionApply").click()
            page.wait_for_function("!document.querySelector('#revisionDialog').open && !document.querySelector('#refine').disabled && document.querySelector('#eventLog').textContent.includes('Updated existing motion')")
            after=state()["project"];assert after["revision"]==before["revision"]+1
            assert after["clips"][0]["id"]==before["clips"][0]["id"] and after["clips"][0]["motion"]=="pop"
            page.locator("#undo").click()
            page.wait_for_function("document.querySelector('#revision').textContent.includes('r'+String("+str(after["revision"]+1)+"))")
            assert state()["project"]["clips"]==before["clips"]
            assert not errors,errors
            browser.close()
        print("PASS: browser refine dialog, selection scope, actual clip motion and one-step undo; no JS errors")
    finally:app.terminate();app.wait(timeout=10)
