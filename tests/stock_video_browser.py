"""Use the real Pexels entry point without keys/network; never mock success."""
import json, os, pathlib, subprocess, tempfile, time, urllib.request
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
PORT=os.environ.get("EG_TEST_PORT","17914")
BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-stock-browser-") as d:
    env=dict(os.environ,EG_DATA=d,EG_PORT=PORT)
    env.pop("EG_PEXELS_KEY",None)
    app=subprocess.Popen([BIN],env=env,stdout=subprocess.DEVNULL)
    def state(): return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=2))
    try:
        for _ in range(100):
            try: initial=state();break
            except OSError: time.sleep(.1)
        else: raise AssertionError("server did not start")
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"): args.append("--single-process")
            options={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"): options["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**options)
            page=browser.new_page(viewport={"width":1280,"height":720})
            errors=[]; outbound=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outbound.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE); page.locator("#findWebMedia").click()
            page.locator("#sourceProvider").select_option("pexels")
            page.locator("#sourceTopic").fill("Original fixture waterfalls")
            assert page.locator("#webSourceDialog a[href='https://www.pexels.com']").is_visible()
            with page.expect_request("**/api/stock-video/search") as sent:
                page.locator("#sourceSearch").click()
            assert sent.value.post_data_json["query"]=="Original fixture waterfalls"
            assert set(sent.value.post_data_json)=={"query","project_id","revision"}
            page.wait_for_function("document.querySelector('#sourceStatus').textContent.includes('EG_PEXELS_KEY')")
            assert page.locator("#sourceImport").is_disabled()
            assert state()["project"]==initial["project"]
            assert not errors,errors
            assert not outbound,outbound
            browser.close()
        print("PASS: real optional Pexels UI requests only public topic + revision context, missing key safely reported, no network download/project mutation")
    finally:
        app.terminate();app.wait(timeout=10)
