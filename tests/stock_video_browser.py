"""Real missing-key failure plus explicitly mocked metadata-only review; no Pexels request."""
import json, os, pathlib, subprocess, tempfile, time, urllib.request, urllib.error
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
        token=json.load(urllib.request.urlopen(BASE+"/api/session",timeout=5))["token"]
        invalid=urllib.request.Request(BASE+"/api/generate",json.dumps({"provider":"local","brief":"Test unscoped fit","duration":15,"scoped_subject_fit":True}).encode(),headers={"Content-Type":"application/json","X-EG-Token":token,"X-EG-Project":initial["project_id"]})
        try: urllib.request.urlopen(invalid,timeout=5)
        except urllib.error.HTTPError as e:
            assert e.code==400 and "explicitly selected local sourced-video montage" in e.read().decode(),e.code
        else: raise AssertionError("unscoped smart fit unexpectedly accepted")
        assert state()["project"]==initial["project"]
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
            page.goto(BASE); page.wait_for_function("!document.querySelector('#findWebMedia').disabled"); page.locator("#duration").select_option("45"); page.locator("#findWebMedia").click()
            smart=page.locator("#sourceSubjectFit");sound=page.locator("#sourceSoundDesign")
            assert smart.is_hidden() and smart.is_disabled() and not smart.is_checked()
            assert sound.is_hidden() and sound.is_disabled() and not sound.is_checked()
            page.locator("#sourceProvider").select_option("pexels")
            assert smart.is_visible() and smart.is_enabled() and not smart.is_checked()
            assert sound.is_visible() and sound.is_enabled() and not sound.is_checked();sound.check()
            smart.check()
            page.locator("#sourceProvider").select_option("commons")
            assert smart.is_hidden() and smart.is_disabled() and not smart.is_checked()
            assert sound.is_hidden() and sound.is_disabled() and not sound.is_checked()
            page.locator("#sourceProvider").select_option("pexels")
            assert not smart.is_checked()
            smart.check()
            page.locator("#sourceTopic").fill("Original fixture waterfalls")
            assert page.locator("#webSourceDialog a[href='https://www.pexels.com']").is_visible()
            with page.expect_request("**/api/stock-video/search") as sent:
                page.locator("#sourceSearch").click()
            assert sent.value.post_data_json["query"]=="Original fixture waterfalls"
            assert set(sent.value.post_data_json)=={"query","project_id","revision","target_duration"}
            assert sent.value.post_data_json["target_duration"]==45
            assert "scoped_subject_fit" not in sent.value.post_data_json and "scoped_sound_design" not in sent.value.post_data_json
            page.wait_for_function("document.querySelector('#sourceStatus').textContent.includes('EG_PEXELS_KEY')")
            assert page.locator("#sourceImport").is_disabled()
            assert state()["project"]==initial["project"]
            # Explicitly mock only the local search response: prove ranked
            # defaults while preserving upstream DOM order and no import.
            candidates=[{"id":i,"width":720,"height":1280,"duration":15,"source":{"title":f"Fixture {i}","author":"Fixture","license":"Pexels License","license_url":"https://www.pexels.com/license/","page":"https://www.pexels.com/video/fixture-123/"}} for i in ["a","b","c","d"]]
            page.route("**/api/stock-video/search",lambda r:r.fulfill(json={"search_id":"fixture","candidates":candidates,"recommended_ids":["d","b"]}))
            page.locator("#sourceSearch").click()
            page.wait_for_function("document.querySelectorAll('#sourceResults input').length===4")
            assert page.locator("#sourceResults input").evaluate_all("xs=>xs.map(x=>x.value)")==["a","b","c","d"]
            assert page.locator("#sourceResults input:checked").evaluate_all("xs=>xs.map(x=>x.value)")==["b","d"]
            assert "new 9:16 montage fit" in page.locator("#sourceStatus").inner_text()
            assert page.locator("#sourceImport").is_enabled()
            assert state()["project"]==initial["project"]
            page.locator("#sourceClose").click()
            page.locator("#findWebMedia").click()
            page.locator("#sourceProvider").select_option("pexels")
            assert smart.is_visible() and not smart.is_checked()
            page.locator("#sourceClose").click()
            # Simulate a configured remote provider for the local visibility check only.
            # No key is configured and no remote Generate call is made.
            page.locator("#provider option[value=freellm]").evaluate("(option)=>option.disabled=false")
            page.locator("#provider").select_option("freellm")
            page.locator("#findWebMedia").click()
            page.locator("#sourceProvider").select_option("pexels")
            assert smart.is_hidden() and smart.is_disabled()
            page.locator("#sourceClose").click()
            page.locator("#provider").select_option("local")
            page.locator("#localDesign").select_option("reference_edit")
            page.locator("#findWebMedia").click()
            page.locator("#sourceProvider").select_option("pexels")
            assert smart.is_hidden() and smart.is_disabled()
            assert not errors,errors
            assert not outbound,outbound
            browser.close()
        print("PASS: real optional Pexels UI requests only public topic + local duration/revision context, missing key safely reported, no network download/project mutation; mocked recommendations preserve upstream review order")
    finally:
        app.terminate();app.wait(timeout=10)
