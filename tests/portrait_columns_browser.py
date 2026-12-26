"""Actual native portrait-column editor and export test using supplied data.

Original synthetic project and previously supplied 20k/40k comparison values;
no provider access, external assets or model dependencies.
"""
import base64,io,json,os,pathlib,subprocess,tempfile,time,urllib.request,uuid
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17946"));BASE=f"http://127.0.0.1:{PORT}"
BIN=os.environ.get("EG_TEST_BINARY",os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu")))
with tempfile.TemporaryDirectory(prefix="eg-portrait-columns-") as td:
    path=pathlib.Path(td);data=path/"data"
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    try:
        def get(p):
            with urllib.request.urlopen(BASE+p,timeout=5) as r:return json.load(r)
        for _ in range(120):
            try:session=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise AssertionError("service unavailable")
        project_id=get("/api/state")["project_id"]
        def project():return get("/api/state")["project"]
        def edit(cmd):
            body=json.dumps({"revision":project()["revision"],"command":cmd}).encode()
            req=urllib.request.Request(BASE+"/api/edit",body,{"Content-Type":"application/json","X-EG-Token":session["token"],"X-EG-Project":project_id})
            return json.load(urllib.request.urlopen(req,timeout=15))
        edit({"op":"reset","title":"Native comparison proof","duration":2,"brief":"20,000 and 40,000 units sold; source supplied."})
        edit({"op":"add","clip":{"id":uuid.uuid4().hex,"track":"Scenes","start":0,"duration":2,"text":"","presentation":"clean","style":"ink","motion":"none","color":"#ffb049"}})
        with sync_playwright() as pw:
            chromium=os.environ.get("EG_CHROMIUM")
            flags=["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):flags.append("--single-process")
            browser=pw.chromium.launch(headless=True,args=flags,**({"executable_path":chromium} if chromium else {}))
            page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator(".asset-card").filter(has_text="Portrait columns").click()
            page.wait_for_selector("#motionCard:not([hidden])")
            assert page.locator("#graphicLayout").input_value()=="portrait_columns"
            for name,value in {"clipText":"SALES DOUBLED","graphicSubtitle":"India / RX100","graphicSource":"Yamaha News No. 241 (1988), p. 2","graphicUnit":"units sold","graphicLabel0":"1986","graphicLabel1":"1987","graphicValue0":"20000","graphicValue1":"40000","graphicWidth":"0.86","graphicEntry":"12","clipColor":"#ffb049"}.items():
                page.locator("#"+name).fill(value)
            page.locator("#graphicEase").select_option("linear")
            page.locator("#apply").click()
            page.wait_for_function("Array.from(document.querySelectorAll('.clip-label')).some(el=>el.textContent==='SALES DOUBLED')")
            def card():return next(c for c in project()["clips"] if c["track"]=="Graphics")
            c=card();g=c["graphic"]
            assert g["layout"]=="portrait_columns" and g["source"]=="Yamaha News No. 241 (1988), p. 2"
            assert g["items"]==[{"label":"1986","value":20000},{"label":"1987","value":40000}]
            def frame(n):
                page.locator("#scrub").evaluate("(e,t)=>{e.value=t;e.dispatchEvent(new Event('input'))}",n/30)
                page.wait_for_timeout(320)
                raw=base64.b64decode(page.locator("#canvas").evaluate("e=>e.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            def point(im,x,y):
                scale=g["width"]*1080/760
                return (round((g["anchor_x"]*1080+x*scale)*im.width/1080),round((g["anchor_y"]*1920+y*scale)*im.height/1920))
            def heights(im,tol):
                # Clip-relative baseline y=310, upper plot y=-225; both share
                # the exact zero origin. Inspect color runs through bar centers.
                values=[]
                for x,col in [(-104.25,(74,206,200)),(197.25,(255,176,73))]:
                    px,y0=point(im,x,-225);_,y1=point(im,x,310)
                    n=sum(max(abs(a-b) for a,b in zip(im.getpixel((px,y)),col))<=tol for y in range(y0,y1))
                    values.append(n)
                return values
            early,middle,late=frame(0),frame(6),frame(12)
            factor=g["width"]*1080/760*late.height/1920
            for im,mult in [(early,0),(middle,.5),(late,1)]:
                actual=heights(im,5);expected=[267.5*factor*mult,535*factor*mult]
                assert all(abs(a-b)<=3 for a,b in zip(actual,expected)),(actual,expected)
            assert frame(6).tobytes()==middle.tobytes()
            page.reload();page.wait_for_selector(f'.clip[data-id="{c["id"]}"]')
            assert frame(12).tobytes()==late.tobytes()
            page.locator(f'.clip[data-id="{c["id"]}"]').click();assert page.locator("#graphicSource").input_value()==g["source"]
            assert "28 logical px or larger" in page.locator("#graphicPortraitHint").inner_text()
            # Negative: manual base-scale extreme should not silently publish
            # tiny data labels. Verify visible warning and actual export refusal.
            page.locator("#clipScale").focus();page.keyboard.press("Home");assert float(page.locator("#clipScale").input_value())==.5
            page.locator("#apply").click()
            page.wait_for_function("document.querySelector('#graphicPortraitHint').textContent.includes('below 28')")
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("document.querySelector('#exportProgress').textContent.includes('below 28 logical px')",timeout=60000)
            assert page.locator("#resultLink").is_hidden()
            page.locator("#undo").click();page.wait_for_function("Number(document.querySelector('#clipScale').value)===1")
            assert frame(12).tobytes()==late.tobytes()
            page.locator("#export").click();page.wait_for_selector("#resultLink:not([hidden])",timeout=120000)
            gui=path/"gui.mp4";gui.write_bytes(urllib.request.urlopen(BASE+page.locator("#resultLink").get_attribute("href"),timeout=10).read())
            assert not errors,errors
            browser.close()
        png=path/"decoded.png"
        subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(gui),"-vf","select=eq(n\\,12)","-frames:v","1","-threads","1",str(png)],check=True)
        decoded=Image.open(png).convert("RGB");assert decoded.size==(720,1280)
        expected=[267.5*g["width"]*1080/760*1280/1920,535*g["width"]*1080/760*1280/1920]
        actual=heights(decoded,22);assert all(abs(a-b)<=5 for a,b in zip(actual,expected)),(actual,expected)
        cli=path/"cli.mp4";cmd=["python3",str(ROOT/"scripts/headless-export.py"),"--connect-port",str(PORT),"--project",project_id,"--quality","720p","--output",str(cli),"--chromium-arg=--no-sandbox"]
        if chromium:cmd+=["--chromium",chromium]
        if os.environ.get("EG_TEST_SINGLE_PROCESS"):cmd+=["--chromium-arg=--single-process"]
        subprocess.run(cmd,check=True,timeout=180)
        def hashes(p):
            s=subprocess.check_output(["ffmpeg","-v","error","-xerror","-i",str(p),"-map","0:v:0","-f","framemd5","-"])
            return [line.split(b",")[-1].strip() for line in s.splitlines() if not line.startswith(b"#")]
        a,b=hashes(gui),hashes(cli)
        output=os.environ.get("EG_TEST_OUTPUT")
        if output:
            out=pathlib.Path(output);out.mkdir(parents=True,exist_ok=True);late.save(out/"portrait-preview.png");decoded.save(out/"portrait-decoded.png")
            (out/"portrait-gui.mp4").write_bytes(gui.read_bytes());(out/"portrait-cli.mp4").write_bytes(cli.read_bytes())
        assert len(a)==60 and a==b,(len(a),len(b),[i for i,(x,y) in enumerate(zip(a,b)) if x!=y])
        print(f"PASS actual portrait controls, 0/half/full proportional heights, source persistence, tiny text export refusal, decoded heights {actual}, all 60 GUI/CLI decoded frame MD5s identical")
    finally:
        app.terminate()
        try:app.wait(5)
        except subprocess.TimeoutExpired:app.kill();app.wait()
