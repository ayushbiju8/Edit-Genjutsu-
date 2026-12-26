"""Real local editor reference-only fallback + injected mock result presentation.

No external API key, network search, remote thumbnail, audio or video request.
The mock covers rendering only; Rust unit tests cover transport and parser.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request,urllib.error
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17926"));BASE=f"http://127.0.0.1:{PORT}"
BIN=os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
with tempfile.TemporaryDirectory(prefix="eg-youtube-reference-") as tmp:
    env=dict(os.environ,EG_DATA=tmp,EG_PORT=str(PORT));env.pop("EG_YOUTUBE_KEY",None)
    app=subprocess.Popen([BIN],env=env,stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=4))
    def post(body,token):
        req=urllib.request.Request(BASE+"/api/sources/youtube",json.dumps(body).encode(),{"Content-Type":"application/json","X-EG-Token":token})
        try:
            with urllib.request.urlopen(req,timeout=4) as r:return r.status,json.load(r)
        except urllib.error.HTTPError as e:return e.code,None
    try:
        for _ in range(100):
            try:snap=state();break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("editor failed to start")
        session=json.load(urllib.request.urlopen(BASE+"/api/session",timeout=4))
        body={"query":"Kerala night rain","project_id":snap["project_id"],"revision":snap["revision"]}
        assert post(body,"bad-token")[0]==403
        assert post({**body,"revision":body["revision"]+1},session["token"])[0]==409
        assert post({**body,"query":"x"*161},session["token"])[0]==400
        assert post({**body,"url":"http://localhost"},session["token"])[0] in (400,422)
        assert post(body,session["token"])==(200,{"configured":False,"results":[]})
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1366,"height":768})
            errors=[];external=[];payloads=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:external.append(r.url) if r.url.startswith(("http://","https://")) and not r.url.startswith(BASE) else None)
            page.goto(BASE);page.locator("#findWebMedia").click()
            page.locator("#sourceTopic").fill("Kerala night rain & street")
            page.locator("#youtubeReferenceSearch").click()
            page.wait_for_function("document.querySelector('#youtubeReferenceStatus').textContent.includes('not configured')")
            link=page.locator("#youtubeReferenceResults a")
            assert link.count()==1 and link.get_attribute("href").startswith("https://www.youtube.com/results?search_query=")
            assert not external
            # Mock server JSON at browser boundary to verify safe text and href handling.
            def mock(route):
                req=route.request
                payloads.append(req.post_data_json)
                route.fulfill(json={"configured":True,"results":[
                    {"video_id":"abc123_-XYZ","title":"<img src=x onerror=alert(1)> Mock title","channel":"Mock channel","url":"https://www.youtube.com/watch?v=abc123_-XYZ"},
                    {"video_id":"bad123_-XYZ","title":"Malicious destination","channel":"Other","url":"https://evil.invalid/"},
                ]})
            page.route("**/api/sources/youtube",mock)
            page.locator("#youtubeReferenceSearch").click()
            page.wait_for_function("document.querySelector('#youtubeReferenceStatus').textContent.includes('1 YouTube references')")
            results=page.locator("#youtubeReferenceResults")
            assert results.locator("img").count()==0
            assert "<img src=x onerror=alert(1)> Mock title" in results.text_content()
            assert "Malicious destination" not in results.text_content()
            assert results.locator('a[href="https://www.youtube.com/watch?v=abc123_-XYZ"]').count()==1
            assert payloads==[{**body,"query":"Kerala night rain & street"}]
            assert not external
            page.locator("#sourceTopic").fill("another public topic")
            assert results.locator("a").count()==0
            page.locator("#sourceClose").click();page.locator("#findWebMedia").click()
            assert results.locator("a").count()==0
            assert state()["revision"]==snap["revision"] and state()["project"]["assets"]==snap["project"]["assets"]
            assert not errors,errors
            print("PASS actual unauthenticated/stale/bad request rejection, no-key link-only editor, mock reference rendering, exact public-topic payload, no external requests/media, no persisted state or JS errors.")
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10)
