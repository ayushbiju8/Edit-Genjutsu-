"""Regression: persisted exact frame boundaries must paint caption on frame 7,
not skip it or overlap the adjacent caption.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17897"));BASE=f"http://127.0.0.1:{PORT}"
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
with tempfile.TemporaryDirectory(prefix="eg-caption-boundary-") as temp:
    app=None;token=""
    def request(path,body=None):
        headers={}
        if body is not None:
            headers={"X-EG-Token":token,"Content-Type":"application/json"}
            body=json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,body,headers),timeout=10))
    def start():
        global app,token
        app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=temp,EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
        for _ in range(100):
            try:token=request("/api/session")["token"];return
            except OSError:time.sleep(.05)
        raise AssertionError("app did not launch")
    def stop():
        global app
        if app:app.terminate();app.wait(timeout=10);app=None
    def state():return request("/api/state")
    def edit(command):return request("/api/edit",{"revision":state()["project"]["revision"],"command":command})
    try:
        start()
        edit({"op":"reset","title":"Boundary fixture","duration":2.0,"brief":"Original test"})
        for id,txt,at,dur in [("first","The quick",7/30,13/30),("next","Brown fox",20/30,3/30)]:
            edit({"op":"add","clip":{"id":id,"text":txt,"track":"Captions","start":at,"duration":dur,"motion":"none","opacity":1}})
        before=state()["project"]
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1366,"height":768})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.add_init_script("""window.egCaptionTexts=[];const f=CanvasRenderingContext2D.prototype.fillText;CanvasRenderingContext2D.prototype.fillText=function(s,...args){window.egCaptionTexts.push(String(s));return f.call(this,s,...args)};""")
            def check_phase():
                page.goto(BASE);page.wait_for_selector('.clip[data-id="first"]')
                for frame,want in [(6,[]),(7,["The quick"]),(19,["The quick"]),(20,["Brown fox"]),(23,[])]:
                    page.evaluate("window.egCaptionTexts=[]")
                    page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",frame/30)
                    page.wait_for_function("window.egCaptionTexts.includes('CREATED WITH CARE')",timeout=10000)
                    drawn=page.evaluate("window.egCaptionTexts.filter(x=>['The quick','Brown fox'].includes(x))")
                    assert drawn==want,(frame,drawn,want)
            check_phase()
            stop();start()
            assert state()["project"]==before,"persisted JSON drift after restart"
            check_phase()
            assert not errors,errors
            browser.close()
        print("PASS: actual Canvas captions on first/last boundaries, no overlap, identical persisted timeline after restart")
    finally:stop()
