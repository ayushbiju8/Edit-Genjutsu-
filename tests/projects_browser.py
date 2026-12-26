"""Real browser project picker, independent timeline, multi-tab switch, restart."""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BASE="http://127.0.0.1:17888"
with tempfile.TemporaryDirectory(prefix="eg-project-ui-") as temp:
    env=dict(os.environ,EG_DATA=temp,EG_PORT="17888")
    binary=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
    app=None
    def start():
        global app
        app=subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL)
        for _ in range(100):
            try:urllib.request.urlopen(BASE+"/api/session",timeout=1).close();return
            except OSError:time.sleep(.05)
        raise AssertionError("server not ready")
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state"))
    def stop():
        global app
        if app is not None:app.terminate();app.wait(timeout=10);app=None
    try:
        start()
        with sync_playwright() as pw:
            opts={"headless":True,"args":["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]}
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):opts["args"].append("--single-process")
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda x:errors.append(str(x)))
            page.goto(BASE);page.wait_for_function("document.querySelector('#projectPicker').value.length===32")
            first=state()["project_id"]
            # Add a real timeline clip, then make a second project using the dialog.
            page.locator("#addText").click()
            page.wait_for_function("document.querySelectorAll('.clip').length===1")
            page.locator("#newProject").click()
            page.locator("#newProjectName").fill("Independent reel")
            page.locator("#projectDialog button[value=create]").click()
            page.wait_for_function("document.querySelector('#projectTitle').textContent==='Independent reel' && !document.querySelector('#projectDialog').open")
            second=state()["project_id"];assert second!=first
            page.wait_for_function("document.querySelectorAll('.clip').length===0")
            page.locator("#projectPicker").select_option(first)
            page.wait_for_function("document.querySelectorAll('.clip').length===1")
            # Another tab observes switched identity and resets timeline automatically.
            tab=browser.new_page(viewport={"width":1440,"height":900})
            tab.on("pageerror",lambda x:errors.append(str(x)));tab.goto(BASE)
            tab.wait_for_function("document.querySelectorAll('.clip').length===1")
            page.locator("#projectPicker").select_option(second)
            tab.wait_for_function("document.querySelector('#projectTitle').textContent==='Independent reel' && document.querySelectorAll('.clip').length===0")
            page.wait_for_function("document.querySelector('#projectPicker').value.length===32 && document.querySelector('#projectTitle').textContent==='Independent reel'")
            tab.close();page.close();browser.close()
            assert not errors,errors
        stop();start();assert state()["project_id"]==second
        print("PASS: browser new-project dialog, timeline isolation, picker switch, second-tab reset, restart active project; no JS errors")
    finally:stop()
