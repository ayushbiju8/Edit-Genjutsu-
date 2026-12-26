"""Native Cinema / Clean actual browser controls and full-frame decoded pixels.
Uses original synthetic two-tone image and local/mock planner only.
Optional EG_LEGACY_BINARY checks exact old release preview pixels too.
"""
import base64,copy,io,json,os,pathlib,shutil,subprocess,tempfile,threading,time,urllib.request
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu")))
PORT=int(os.environ.get("EG_TEST_PORT","17937"));BASE=f"http://127.0.0.1:{PORT}"
PLAN={"title":"Original scenes","scenes":[
 {"headline":"Cinematic scene","detail":"Original fixture","creative":{"presentation":"cinema","accent":"#aaccdd","visual":"asset_1","motion":"none","sticker":"EXPLICIT LABEL"}},
 {"headline":"Clean scene","detail":"","creative":{"presentation":"clean","accent":"#ebaa62","visual":"asset_1","motion":"none"}},
 {"headline":"Framed scene","detail":"Original fixture","creative":{"presentation":"legacy","accent":"#bcf678","visual":"asset_1"}}]}
requests=[]
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        x=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        requests.append(x["messages"][0]["content"])
        p=copy.deepcopy(PLAN)
        if len(requests)>1:p["scenes"][0]["creative"]["presentation"]="custom_html"
        b=json.dumps({"choices":[{"message":{"content":json.dumps(p)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(b)));self.end_headers();self.wfile.write(b)
    def log_message(self,*args):pass

with tempfile.TemporaryDirectory(prefix="eg-cinema-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";source=root/"two-tone.png"
    top=(40,180,220);bottom=(210,70,120)
    im=Image.new("RGB",(800,400),top);ImageDraw.Draw(im).rectangle((0,200,799,399),fill=bottom);im.save(source)
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Handler);threading.Thread(target=gateway.serve_forever,daemon=True).start()
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT),EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="fixture",EG_LLM_MODEL="fixture"),stdout=subprocess.DEVNULL)
    oldapp=None
    def get(path,base=BASE):
        with urllib.request.urlopen(base+path,timeout=5) as r:return json.load(r)
    try:
        for _ in range(100):
            try:session=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise AssertionError("service unavailable")
        pid=get("/api/state")["project_id"]
        def state():return get("/api/state")
        def project():return state()["project"]
        def req(path,payload):
            with urllib.request.urlopen(urllib.request.Request(BASE+path,json.dumps(payload).encode(),{"Content-Type":"application/json","X-EG-Token":session["token"],"X-EG-Project":pid}),timeout=10) as r:return json.load(r)
        def edit(command):return req("/api/edit",{"revision":project()["revision"],"command":command})
        def clip(cid):return next(c for c in project()["clips"] if c["id"]==cid)
        def wait_idle():
            for _ in range(400):
                st=state()
                if not st["running"]:return st
                time.sleep(.1)
            raise AssertionError("job did not settle")
        with sync_playwright() as pw:
            opts={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]}
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):opts["args"].append("--single-process")
            b=pw.chromium.launch(**opts);context=b.new_context(viewport={"width":1440,"height":900});page=context.new_page()
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files(str(source))
            page.wait_for_function("!document.querySelector('#visualInspectionPanel').hidden",timeout=15000)
            a=project()["assets"][0]
            edit({"op":"reset","title":"Full-frame fixture","duration":2,"brief":"Original two-tone fixture"})
            for cid,start in [("a",0),("b",1)]:
                scene={"id":cid,"track":"Scenes","start":start,"duration":1,"text":"Original headline","style":"paper" if cid=="a" else "ink","layout":"editorial","color":"#bdec55","motion":"none"}
                if cid=="b":scene["typography"]={"font":"serif","size":96,"weight":700,"color":"#fff2d2","plate":False,"enter":"none","enter_frames":0,"exit":"none","exit_frames":0,"stagger":0}
                edit({"op":"add","clip":scene})
            original_type=clip("b")["typography"]
            edit({"op":"add","clip":{"id":"media","track":"Media","start":0,"duration":2,"text":"","style":"media","asset_id":a["id"],"color":"#bdec55","motion":"none","effects":{"fit":"cover","frame":True}}})
            page.wait_for_function("document.querySelectorAll('.clip').length===3")
            def frame(n,p=page):
                p.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",n/30)
                p.wait_for_timeout(450)
                raw=base64.b64decode(p.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            legacy={n:frame(n) for n in (0,29,30,59)}
            assert "presentation" not in clip("a") and "presentation" not in clip("b")
            # Optional exact pre-feature release. Temporarily remove the
            # new typography field: the prior binary cannot render custom
            # typography, so comparing it would not measure legacy parity.
            prior=os.environ.get("EG_LEGACY_BINARY")
            if prior:
                unstyled=copy.deepcopy(clip("b"));unstyled.pop("typography",None)
                edit({"op":"update","clip":unstyled})
                revision=project()["revision"]
                page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+r+' ')",arg=revision)
                assert "typography" not in clip("b")
                old_schema={n:frame(n) for n in (0,29,30,59)}
                olddata=root/"old";shutil.copytree(data,olddata,ignore=shutil.ignore_patterns(".workspace.lock","frames","exports","proxies"))
                oldport=PORT+1;oldbase=f"http://127.0.0.1:{oldport}"
                oldapp=subprocess.Popen([prior],env=dict(os.environ,EG_DATA=str(olddata),EG_PORT=str(oldport)),stdout=subprocess.DEVNULL)
                for _ in range(100):
                    try:get("/api/session",oldbase);break
                    except OSError:time.sleep(.1)
                other=page.context.new_page();other.goto(oldbase)
                other.wait_for_function("document.querySelectorAll('.clip').length===3")
                for n in old_schema:
                    assert frame(n,other).tobytes()==old_schema[n].tobytes(),f"legacy changed frame {n}"
                oldapp.terminate();oldapp.wait(10);oldapp=None
                styled=copy.deepcopy(clip("b"));styled["typography"]=original_type
                edit({"op":"update","clip":styled})
                revision=project()["revision"]
                page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+r+' ')",arg=revision)
                assert clip("b")["typography"]==original_type
                for n in legacy:
                    assert frame(n).tobytes()==legacy[n].tobytes(),f"custom style restore changed frame {n}"
                print("PASS byte-identical old-schema pre-feature legacy preview frames and restored new typography",flush=True)
            def change(mode):
                page.locator('.clip[data-id="b"]').click()
                page.locator("#scenePresentation").select_option(mode)
                page.locator("#apply").click()
                page.wait_for_function("!document.querySelector('#apply').disabled")
                assert clip("b").get("presentation","legacy")==mode
            def point(image,x,y):return image.getpixel((int(image.width*x),int(image.height*y)))
            def near(got,want,tol=3):return max(abs(a-b) for a,b in zip(got,want))<=tol
            change("clean")
            clean={n:frame(n) for n in (30,59)}
            assert frame(0).tobytes()==legacy[0].tobytes() and frame(29).tobytes()==legacy[29].tobytes()
            for image in clean.values():
                for x in (.01,.30,.70,.99):
                    assert near(point(image,x,.01),top),(x,point(image,x,.01))
                    assert near(point(image,x,.99),bottom),(x,point(image,x,.99))
                # No frame, boilerplate or title: only source colors, except the
                # subpixel transition between the synthetic half-image colors.
                valid=sum(1 for r,g,b in image.getdata() if near((r,g,b),top) or near((r,g,b),bottom))
                assert valid/(image.width*image.height)>.99
            page.locator("#undo").click();page.wait_for_function("document.querySelector('#scenePresentation').value==='legacy'")
            assert frame(30).tobytes()==legacy[30].tobytes()
            page.locator("#redo").click();page.wait_for_function("document.querySelector('#scenePresentation').value==='clean'")
            assert frame(30).tobytes()==clean[30].tobytes()
            # Existing explicit graphics/captions are not destroyed by clean mode.
            cap={"id":"caption","track":"Captions","start":1,"duration":1,"text":"Original caption","motion":"none","color":"#ffffff"}
            edit({"op":"add","clip":cap});page.wait_for_function("document.querySelectorAll('.clip').length===4")
            assert frame(45).tobytes()!=clean[30].tobytes();assert clip("caption")["text"]=="Original caption"
            edit({"op":"remove","id":"caption"});page.wait_for_function("document.querySelectorAll('.clip').length===3")
            # Clean hides typography controls. Select a legacy unstyled scene to
            # leave stale unchecked controls, then switch clean→cinema in one
            # Apply; stored optional style must survive untouched.
            page.locator('.clip[data-id="a"]').click()
            assert not page.locator("#typeEnabled").is_checked()
            page.locator('.clip[data-id="b"]').click()
            assert page.locator("#typographyPanel").is_hidden()
            change("cinema");cin=frame(45)
            assert clip("b")["typography"]==original_type
            page.locator("#undo").click();page.wait_for_function("document.querySelector('#scenePresentation').value==='clean'")
            assert clip("b")["typography"]==original_type and page.locator("#typographyPanel").is_hidden()
            page.locator("#redo").click();page.wait_for_function("document.querySelector('#scenePresentation').value==='cinema'")
            assert clip("b")["typography"]==original_type
            assert near(point(cin,.01,.01),top)
            assert not near(point(cin,.5,.99),bottom)
            # Actual headline is above media (white ink in the lower title zone).
            title_region=cin.crop((int(cin.width*.1),int(cin.height*.60),int(cin.width*.9),int(cin.height*.83)))
            expected=tuple(int(original_type["color"][i:i+2],16) for i in (1,3,5))
            ink_pixels=sum(1 for pixel in title_region.getdata() if near(pixel,expected,12))
            print("Cinema requested title color",expected,"matching pixels",ink_pixels,flush=True)
            assert ink_pixels>200,(expected,ink_pixels)
            out=os.environ.get("EG_TEST_OUTPUT")
            if out:
                out=pathlib.Path(out);out.mkdir(parents=True,exist_ok=True)
                legacy[30].save(out/"legacy-framed.png");clean[30].save(out/"clean-full-bleed.png");cin.save(out/"cinema-headline.png")
                page.locator("#presentationField").scroll_into_view_if_needed();page.screenshot(path=str(out/"cinema-inspector.png"))
            change("clean")
            # Media contain is still a real fit setting, not an automatic crop.
            page.locator('.clip[data-id="media"]').click()
            if not page.locator("#mediaEffects").evaluate("el=>el.open"):page.locator("#mediaEffects summary").click()
            page.locator("#effectFit").select_option("contain");page.locator("#apply").click()
            page.wait_for_function("!document.querySelector('#apply').disabled")
            contained=frame(45)
            assert near(point(contained,.5,.02),(9,11,16)) # ink scene neutral matte
            assert near(point(contained,.5,.44),top) and near(point(contained,.5,.56),bottom)
            page.locator("#effectFit").select_option("cover");page.locator("#apply").click();page.wait_for_function("!document.querySelector('#apply').disabled")
            assert frame(45).tobytes()==clean[30].tobytes()
            # Split/trim preserve typed mode, including history and reload.
            page.locator('.clip[data-id="b"]').click();frame(45);page.locator("#split").click()
            page.wait_for_function("document.querySelectorAll('.clip').length===4")
            right=next(c for c in project()["clips"] if c["track"]=="Scenes" and c["start"]>1.1)
            assert right["presentation"]=="clean" and clip("b")["presentation"]=="clean"
            assert frame(59).tobytes()==clean[59].tobytes()
            edit({"op":"trim","id":right["id"],"start":1.6,"end":2})
            assert clip(right["id"])["presentation"]=="clean"
            req("/api/history/undo",{});page.wait_for_timeout(800)
            req("/api/history/undo",{});page.wait_for_function("document.querySelectorAll('.clip').length===3")
            page.reload();page.wait_for_selector('.clip[data-id="b"]')
            assert frame(59).tobytes()==clean[59].tobytes()
            # Transactional actual local presentation refinement, not resetting media.
            before=project()
            req("/api/revise",{"project_id":pid,"revision":before["revision"],"brief":"Cinema presentation","provider":"local","clip_id":"b"})
            st=wait_idle();assert clip("b")["presentation"]=="cinema" and st["project"]["revision"]==before["revision"]+1
            assert clip("media")==next(c for c in before["clips"] if c["id"]=="media")
            req("/api/history/undo",{});page.wait_for_timeout(900)
            assert frame(59).tobytes()==clean[59].tobytes()
            print("PASS actual scene inspector, clean edges, title-after-media, contain, undo/redo, split/trim, reload and scoped local Refine",flush=True)
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=180000)
            file=data/page.locator("#resultLink").get_attribute("href").lstrip("/")
            for n in (30,59):
                png=root/f"decoded-{n}.png"
                subprocess.run(["ffmpeg","-v","error","-i",str(file),"-vf",f"select=eq(n\\,{n})","-frames:v","1","-threads","1","-y",str(png)],check=True)
                image=Image.open(png).convert("RGB");assert image.size==(720,1280)
                for x in (.01,.99):
                    assert near(point(image,x,.01),top,9) and near(point(image,x,.99),bottom,9)
                if out:image.save(out/f"clean-decoded-{n}.png")
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=nb_frames","-of","json",str(file)]))
            assert int(info["streams"][0]["nb_frames"])==60
            assert not errors,errors;b.close()
            print("PASS actual 60-frame 720p encoding, decoded clean full-screen edges at scene start/end, no JS errors",flush=True)
        # Real structured model plan: nonlegacy scenes skip generic numbering stamps.
        req("/api/generate",{"brief":"Original fixture. Second beat. Third beat.","provider":"freellm","duration":5})
        st=wait_idle();assert not any(e["phase"]=="failed" for e in st["events"]),st["events"][-1]
        scenes=[c for c in st["project"]["clips"] if c["track"]=="Scenes"]
        assert [c.get("presentation","legacy") for c in scenes]==["cinema","clean","legacy"]
        stamps=[c for c in st["project"]["clips"] if c["track"]=="Graphics"]
        assert len(stamps)==2
        assert any(c["text"]=="EXPLICIT LABEL" and c["color"]=="#aaccdd" for c in stamps)
        assert any(c["color"]=="#bcf678" for c in stamps)
        assert any(c["track"]=="Captions" and c["text"]=="Original fixture" and scenes[0]["start"]<=c["start"]<scenes[0]["start"]+scenes[0]["duration"] for c in st["project"]["clips"])
        clean_scene=scenes[1]
        assert not any(c["track"]=="Captions" and clean_scene["start"]<=c["start"]<clean_scene["start"]+clean_scene["duration"] for c in st["project"]["clips"])
        rev=st["revision"];existing=st["project"]
        req("/api/generate",{"brief":"Original fixture. Second beat. Third beat.","provider":"freellm","duration":5})
        st=wait_idle();assert st["revision"]==rev and st["project"]==existing
        assert any(e["phase"]=="failed" for e in st["events"])
        assert "optional presentation legacy|cinema|clean" in requests[0]
        # Local Cinema preset actual still-image keyframes and no generic numbers.
        last_seq=max((e["seq"] for e in st["events"]),default=0)
        req("/api/generate",{"brief":"First original fixture. Second beat. End.","provider":"local","local_design":"cinema","duration":5})
        st=wait_idle();assert not any(e["phase"]=="failed" for e in st["events"] if e["seq"]>last_seq),st["events"][-1]
        scenes=[c for c in st["project"]["clips"] if c["track"]=="Scenes"]
        media=[c for c in st["project"]["clips"] if c["track"]=="Media"]
        assert scenes and all(c["presentation"]=="cinema" for c in scenes)
        assert media and all(c["effects"]["fit"]=="cover" and not c["effects"]["frame"] and len(c["keyframes"])==2 and c["keyframes"][-1]["value"]==1.08 for c in media)
        assert not any(c["track"] in ("Graphics","Captions") for c in st["project"]["clips"])
        assert any(e["worker"]=="Motion" and "full-bleed still-image push-in" in e["message"] for e in st["events"])
        req("/api/generate",{"brief":"First original fixture. Second beat. End.","provider":"local","local_design":"classic","duration":5})
        st=wait_idle()
        assert [c["text"] for c in st["project"]["clips"] if c["track"]=="Graphics"]==["INTRO","FOCUS","TAKEAWAY"]
        assert [c["text"] for c in st["project"]["clips"] if c["track"]=="Captions"]==["First original fixture","Second beat","End"]
        print("PASS mock model chooses each typed mode, unknown mode atomically rejected, actual local Cinema creates editable cover push-ins without generic stamps or duplicate captions; Classic retains both",flush=True)
    finally:
        if oldapp:oldapp.terminate();oldapp.wait(10)
        app.terminate();app.wait(10);gateway.shutdown()
