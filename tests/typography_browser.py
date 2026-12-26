"""Real browser/UI generation, typography state and interactive/headless parity.
Original synthetic script, mock model, no internet or media services.
"""
import base64, copy, io, json, os, pathlib, subprocess, tempfile, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17927"))
BASE=f"http://127.0.0.1:{PORT}"
STYLE={"font":"sans","size":96,"weight":900,"align":"center","color":"#f4f0de","plate":True,"plate_color":"#142633","stroke":0,"shadow":False,"max_lines":3,"enter":"rise","enter_frames":9,"exit":"fade","exit_frames":5,"stagger":2}
PLAN={"title":"A better morning","scenes":[
 {"headline":"Make room for focus","detail":"One mindful habit at a time","creative":{"typography":STYLE}},
 {"headline":"KEEP IT SIMPLE","detail":"Design the quiet hour","creative":{"typography":{**STYLE,"font":"mono","size":68,"enter":"pop"}}},
 {"headline":"Small steps matter","detail":"A small change makes a difference","creative":{"typography":{**STYLE,"font":"serif","size":74}}}]}
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        raw=json.dumps({"choices":[{"message":{"content":json.dumps(PLAN)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
    def log_message(self,*args):pass
with tempfile.TemporaryDirectory(prefix="eg-typing-") as td:
    folder=pathlib.Path(td)
    llm=ThreadingHTTPServer(("127.0.0.1",0),Handler);threading.Thread(target=llm.serve_forever,daemon=True).start()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(folder/"data"),EG_PORT=str(PORT),EG_LLM_URL=f"http://127.0.0.1:{llm.server_port}/v1",EG_LLM_KEY="mock-key",EG_LLM_MODEL="mock-free"),stdout=subprocess.DEVNULL)
    def get(path):return json.load(urllib.request.urlopen(BASE+path,timeout=5))
    def state():return get("/api/state")
    try:
        for _ in range(100):
            try: session=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("service failed to start")
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            chromium=os.environ.get("EG_CHROMIUM")
            br=pw.chromium.launch(headless=True,args=args,**({"executable_path":chromium} if chromium else {}))
            page=br.new_page(viewport={"width":1600,"height":980})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE)
            page.locator("#provider").select_option("freellm")
            page.locator("#duration").evaluate("el=>{el.add(new Option('5 sec','5'));el.value='5'}")
            page.locator("#brief").fill("Create a short original film about a quiet morning.")
            page.locator("#run").click()
            try:page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=9",timeout=30000)
            except Exception:
                print("Generate debug",errors,state().get("events",[])[-10:],page.locator("#toast").inner_text(),flush=True);raise
            snap=state();clips=snap["project"]["clips"]
            scenes=[c for c in clips if c["track"]=="Scenes"]
            assert [c["typography"]["font"] for c in scenes]==["sans","mono","serif"]
            assert all(any(e.get("target")==c["id"] and e["phase"]=="committed" and "kinetic headline" in e["message"] for e in snap["events"]) for c in scenes)
            def frame(n):
                page.locator("#scrub").evaluate("(e,t)=>{e.value=t;e.dispatchEvent(new Event('input'))}",n/30)
                page.wait_for_timeout(350)
                raw=base64.b64decode(page.locator("#canvas").evaluate("e=>e.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            start=frame(0);held=frame(18);rerender=frame(0)
            title=lambda im:im.crop((int(im.width*.1),int(im.height*.14),int(im.width*.9),int(im.height*.38)))
            assert start.tobytes()==rerender.tobytes()
            assert ImageChops.difference(title(start),title(held)).getbbox() is not None
            # The primary title begins partly visible on each hard cut; a
            # fully invisible body entrance cannot create a blank hook frame.
            second_cut=frame(round(scenes[1]["start"]*30))
            # The held title region starts at y~=150 in 540x960 preview.
            crop=second_cut.crop((60,150,480,225))
            assert sum(1 for r,g,b in crop.getdata() if r<215 and b>70)>1500
            first=scenes[0]
            page.locator(f'.clip[data-id="{first["id"]}"]').click()
            page.locator("#typographyPanel summary").click()
            assert page.locator("#typeEnabled").is_checked()
            # Change real style via inspector and verify project persistence.
            page.locator("#type_font").select_option("serif")
            page.locator("#type_size").fill("86")
            page.locator("#type_enter").select_option("none")
            page.locator("#apply").click()
            page.wait_for_function("!document.querySelector('#apply').disabled")
            def stored():return next(c for c in state()["project"]["clips"] if c["id"]==first["id"])
            assert stored()["typography"]["font"]=="serif"
            edited=frame(18);assert ImageChops.difference(title(held),title(edited)).getbbox()
            page.locator("#undo").click();page.wait_for_function("document.querySelector('#type_font').value==='sans'");assert frame(18).tobytes()==held.tobytes()
            page.locator("#redo").click();page.wait_for_function("document.querySelector('#type_font').value==='serif'");assert frame(18).tobytes()==edited.tobytes()
            page.reload();page.wait_for_selector(f'.clip[data-id="{first["id"]}"]')
            assert frame(18).tobytes()==edited.tobytes()
            # Legacy clip has no style; enabling on Graphics and Captions must
            # preserve their timing and text fields.
            for track in ["Graphics","Captions"]:
                c=next(x for x in state()["project"]["clips"] if x["track"]==track)
                assert "typography" not in c
                page.locator(f'.clip[data-id="{c["id"]}"]').click()
                if not page.locator("#typographyPanel").evaluate("e=>e.open"):page.locator("#typographyPanel summary").click()
                page.locator("#typeEnabled").check()
                page.locator("#typePreset").select_option("caption" if track=="Captions" else "callout")
                page.locator("#type_size").fill("48")
                page.locator("#type_enter").select_option("none")
                page.locator("#type_exit").select_option("none")
                page.locator("#apply").click();page.wait_for_function("!document.querySelector('#apply').disabled")
                after=next(x for x in state()["project"]["clips"] if x["id"]==c["id"])
                assert after["text"]==c["text"]
                assert (round(after["start"]*30),round(after["duration"]*30))==(round(c["start"]*30),round(c["duration"]*30))
                assert after["typography"]["size"]==48
            # A deliberately overcrowded styled caption must block actual export
            # rather than automatically rendering microscopic text.
            previous_caption=after
            page.locator("#clipText").fill("Oversized uninterrupted content "*24)
            page.locator("#apply").click();page.wait_for_function("!document.querySelector('#apply').disabled")
            page.wait_for_function("document.querySelector('#typeWarning').textContent.includes('export blocked')")
            page.locator("#exportQuality").select_option("720p")
            page.locator("#export").click()
            page.wait_for_function("document.querySelector('#exportProgress').textContent.includes('Typography too small')",timeout=90000)
            assert page.locator("#resultLink").is_hidden()
            page.locator("#undo").click()
            page.wait_for_function("(text)=>document.querySelector('#clipText').value===text",arg=previous_caption["text"])
            assert not errors,errors
            page.locator("#exportQuality").select_option("720p")
            page.locator("#export").click();page.wait_for_selector("#resultLink:not([hidden])",timeout=120000)
            gui=folder/"gui.mp4";gui.write_bytes(urllib.request.urlopen(BASE+page.locator("#resultLink").get_attribute("href"),timeout=15).read())
            projectid=state()["project_id"]
            br.close()
            output=os.environ.get("EG_TEST_OUTPUT")
            if output:
                pathlib.Path(output).mkdir(parents=True,exist_ok=True);(pathlib.Path(output)/"typography-gui.mp4").write_bytes(gui.read_bytes());edited.save(pathlib.Path(output)/"hero.png")
        # Reuse same project and renderer in explicit connected headless mode.
        cli=folder/"cli.mp4"
        cmd=["python3",str(ROOT/"scripts/headless-export.py"),"--connect-port",str(PORT),"--project",projectid,"--quality","720p","--output",str(cli),"--chromium-arg=--no-sandbox"]
        if chromium:cmd+=["--chromium",chromium]
        if os.environ.get("EG_TEST_SINGLE_PROCESS"):cmd+=["--chromium-arg=--single-process"]
        subprocess.run(cmd,check=True,timeout=180)
        def md5s(p):
            raw=subprocess.check_output(["ffmpeg","-v","error","-xerror","-i",str(p),"-map","0:v:0","-f","framemd5","-"])
            return [line.split(b",")[-1].strip() for line in raw.splitlines() if not line.startswith(b"#")]
        a,b=md5s(gui),md5s(cli)
        if output:
            (pathlib.Path(output)/"typography-cli.mp4").write_bytes(cli.read_bytes())
        differences=[i for i,(x,y) in enumerate(zip(a,b)) if x!=y]
        assert len(a)==150 and a==b,(len(a),len(b),"different frames",len(differences),differences[:30])
        print("PASS true worker style, inspector edit, undo/redo/reload, caption timing preservation, deterministic seek and all 150 decoded GUI/headless frame MD5s identical")
    finally:
        app.terminate()
        try:app.wait(5)
        except subprocess.TimeoutExpired:app.kill();app.wait()
        llm.shutdown()
