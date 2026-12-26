"""One model request -> typed editable conceptual diagram -> actual MP4.
Local loopback mock only, no live model or external media. Invalid model
plans must fail before the user's existing timeline is reset.
"""
import copy,json,os,pathlib,subprocess,tempfile,threading,time,urllib.request
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17972"));BASE=f"http://127.0.0.1:{PORT}"
BRIEF="Signal flow: Input -> Process -> Output. Show a conceptual illustration."
def primitive(kind,x,y,x2,y2,**opts):
    return {**dict(kind=kind,x=x,y=y,x2=x2,y2=y2,fill="#142033",stroke="none",stroke_width=3,text="",font_size=40,opacity=1,enter_frame=0,enter_frames=0),**opts}
primitives=[primitive("rect",.08,.16,.92,.80,fill="#122135",stroke="#536b85"),
            primitive("label",.15,.175,.85,.23,text="Signal flow",fill="#ffffff",font_size=52),
            primitive("arrow",.50,.35,.50,.43,stroke="#83e6d1",stroke_width=8,enter_frame=8,enter_frames=6),
            primitive("arrow",.50,.53,.50,.61,stroke="#83e6d1",stroke_width=8,enter_frame=16,enter_frames=6)]
for y,text,delay in [(.25,"Input",0),(.43,"Process",8),(.61,"Output",16)]:
    primitives.extend([primitive("rect",.22,y,.78,y+.1,fill="#253c55",stroke="#7eb3bf",enter_frame=delay,enter_frames=4),
                       primitive("label",.25,y+.008,.75,y+.092,text=text,fill="#ffffff",font_size=48,enter_frame=delay,enter_frames=4)])
PLAN={"title":"Signal flow","scenes":[
    {"headline":"Signal flow","detail":"","creative":{"weight":3,"presentation":"clean","visual":"asset_1","motion":"none","theme":"ink",
        "diagram":{"title":"Signal flow","intent":"conceptual","spec":{"layer":1,"primitives":primitives}}}},
    {"headline":"Process","detail":"","creative":{"presentation":"clean","visual":"asset_1","motion":"none","theme":"ink"}},
    {"headline":"Output","detail":"","creative":{"presentation":"clean","visual":"asset_1","motion":"none","theme":"ink"}}]}
requests=[]
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        x=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        requests.append(x["messages"][0]["content"])
        p=copy.deepcopy(PLAN);d=p["scenes"][0]["creative"]["diagram"]["spec"]
        if len(requests)==2:d["primitives"][0]["y"]=.06
        elif len(requests)==3:d["primitives"][1]["text"]="Unverified stage"
        elif len(requests)==4:p["scenes"][0]["creative"]["graphic"]={"title":"Counterexample","spec":{"kind":"metric","items":[{"label":"Example","value":2}]}}
        elif len(requests)==5:d["primitives"][0]["kind"]="html"
        elif len(requests)==6:
            for scene in p["scenes"][1:]:scene["creative"]["diagram"]=copy.deepcopy(p["scenes"][0]["creative"]["diagram"])
        elif len(requests)==7:p["scenes"][0]["creative"]["diagram"]["intent"]="verified"
        b=json.dumps({"choices":[{"message":{"content":json.dumps(p)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(b)));self.end_headers();self.wfile.write(b)
    def log_message(self,*args):pass

with tempfile.TemporaryDirectory(prefix="eg-diagram-planner-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";source=root/"synthetic-background.png"
    Image.new("RGB",(540,960),(11,17,29)).save(source)
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Handler);threading.Thread(target=gateway.serve_forever,daemon=True).start()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT),EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="fixture",EG_LLM_MODEL="fixture"),stdout=subprocess.DEVNULL)
    def get(path):
        with urllib.request.urlopen(BASE+path,timeout=5) as r:return json.load(r)
    try:
        for _ in range(100):
            try:get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise AssertionError("service unavailable")
        def state():return get("/api/state")
        def seq():return max((e["seq"] for e in state()["events"]),default=0)
        def project():return state()["project"]
        def wait_idle(before,expected_requests):
            for _ in range(600):
                st=state();events=[e for e in st["events"] if e["seq"]>before]
                if len(requests)==expected_requests and events and not st["running"]:return st,events
                time.sleep(.1)
            raise AssertionError("generation never reached idle")
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            b=pw.chromium.launch(headless=True,args=args,**({"executable_path":os.environ["EG_CHROMIUM"]} if os.environ.get("EG_CHROMIUM") else {}))
            page=b.new_page(viewport={"width":1440,"height":900});errors=[];external=[]
            page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:external.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE);page.wait_for_selector("#provider")
            page.locator("#import").set_input_files(str(source));page.wait_for_function("document.querySelectorAll('.asset-card img').length===1")
            page.locator("#brief").fill(BRIEF);page.locator("#provider").select_option("freellm")
            page.locator("#duration").evaluate("e=>{e.add(new Option('5 sec','5'));e.value='5'}")
            before=seq();page.locator("#run").click();st,events=wait_idle(before,1)
            assert not any(e["phase"]=="failed" for e in events),events[-2:]
            assert len(requests)==1 and 'creative.diagram' in requests[0] and 'Conceptual illustration' in requests[0]
            diagrams=[c for c in st["project"]["clips"] if c.get("diagram")]
            assert len(diagrams)==1;d=diagrams[0];cid=d["id"]
            scene=next(c for c in st["project"]["clips"] if c["track"]=="Scenes" and c["start"]==d["start"])
            assert d["track"]=="Graphics" and d["duration"]==scene["duration"] and d["motion"]=="none" and not d["keyframes"]
            assert len(d["diagram"]["primitives"])==12
            assert d["diagram"]["primitives"][-1]["text"]=="Conceptual illustration"
            assert d["diagram"]["primitives"][-1]["opacity"]==1 and d["diagram"]["primitives"][-1]["enter_frames"]==0
            assert [c["id"] for c in st["project"]["clips"] if c["track"]=="Graphics"]==[cid]
            assert any(e["worker"]=="Motion" and e["phase"]=="committed" and e.get("target")==cid and "conceptual diagram" in e["message"] for e in events)
            assert all(c["track"]!="Captions" for c in st["project"]["clips"])
            # User edits actual generated primitive through native inspector.
            page.wait_for_selector(f'.clip[data-id="{cid}"]');page.locator(f'.clip[data-id="{cid}"]').click()
            page.locator("#diagramPrimitive").select_option("6")  # middle node rect
            page.locator("#diagram_fill").fill("#36854e");page.locator("#apply").click()
            page.wait_for_timeout(650)
            edited=next(c for c in project()["clips"] if c["id"]==cid)
            assert edited["diagram"]["primitives"][6]["fill"]=="#36854e"
            # Actual strict encoder output (not a mock/screenshot).
            page.locator("#exportQuality").select_option("720p")
            with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=240000) as res:
                page.locator("#export").click()
            result=res.value.json();assert res.value.ok,result
            page.wait_for_selector("#resultLink:not([hidden])")
            video=data/result["url"].lstrip("/");assert video.is_file() and result["frames"]==150
            # Disclosure visible at first frame; actual edited node at middle.
            def decoded(frame):
                png=root/f"frame-{frame}.png"
                subprocess.run(["ffmpeg","-v","error","-i",str(video),"-vf",f"select=eq(n\\,{frame})","-frames:v","1","-threads","1","-y",str(png)],check=True)
                return Image.open(png).convert("RGB"),png
            first,png0=decoded(0);mid,pm=decoded(40)
            assert first.size==mid.size==(720,1280)
            def near(im,x,y,color,tol=18):
                p=im.getpixel((int(im.width*x),int(im.height*y)))
                assert max(abs(a-b) for a,b in zip(p,color))<=tol,(p,color)
            near(first,.22,.08,(20,32,51))
            near(mid,.24,.48,(54,133,78))
            # Actual disclosure text: enough bright pixels in its box.
            box=first.crop((180,75,540,145))
            assert sum(min(px)>170 for px in box.getdata())>120
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True);first.save(out/"conceptual-disclosure-first.png");mid.save(out/"model-diagram-edited-decoded.png")
            print("PASS actual one-request model diagram, Motion target, app disclosure, native edit, strict 150-frame decoded MP4",flush=True)
            # Invalid plans should not reset or otherwise alter the current project.
            for index,message in [(2,"top band"),(3,"not explicitly supplied"),(4,"no competing"),(5,"valid structured edit plan"),(6,"At most two"),(7,"valid structured edit plan")]:
                old=project();before=seq();page.locator("#run").click();st,events=wait_idle(before,index)
                assert st["project"]==old and st["revision"]==old["revision"],(index,events[-2:])
                assert any(e["phase"]=="failed" and message in e["message"] for e in events),(index,events[-2:])
                page.wait_for_function("!document.querySelector('#run').disabled")
            page.locator("#provider").select_option("local")
            before=seq();page.locator("#run").click();st,events=wait_idle(before,7)
            assert not any(c.get("diagram") for c in st["project"]["clips"])
            assert not any(e["phase"]=="failed" for e in events)
            assert not errors and not external,(errors,external)
            print("PASS invalid geometry, unprovided label, competing card, unsupported primitive/intent and excess diagram count rejected atomically; local rule planner still does not invent diagrams",flush=True)
            b.close()
    finally:app.terminate();app.wait(10);gateway.shutdown()
