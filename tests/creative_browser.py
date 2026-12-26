"""Mock-model creative direction enters real editable clips and the exported pixels.

Uses only original solid-colour imagery and a synthetic measurement tone.
No external credentials or model calls.
"""
import array, base64, copy, io, json, math, os, pathlib, shutil, subprocess, tempfile, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1];BASE="http://127.0.0.1:17885"
PLAN={"title":"Creative direction","scenes":[
    {"headline":"Start with the ocean","detail":"A calm blue opening","creative":{"weight":1,"layout":"hero","theme":"ink","accent":"#40df90","visual":"asset_2","motion":"none","sticker":"OPEN"}},
    {"headline":"Make the change","detail":"A vivid red focal point","creative":{"weight":3,"layout":"poster","theme":"paper","accent":"#ff9555","visual":"asset_1","motion":"none","sticker":"DETAIL"}},
    {"headline":"A final thought","detail":"Close with an original graphic","creative":{"weight":1,"layout":"editorial","theme":"ink","accent":"#b5ec43","visual":"rings","motion":"pop","sticker":"CLOSE"}}
]}
requests=[]
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        payload=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        requests.append(payload["messages"][0]["content"])
        plan=copy.deepcopy(PLAN)
        if len(requests)>1:plan["scenes"][0]["creative"]["visual"]="asset_99"
        raw=json.dumps({"choices":[{"message":{"content":json.dumps(plan)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
    def log_message(self,*args):pass

with tempfile.TemporaryDirectory(prefix="eg-creative-") as tmp:
    root=pathlib.Path(tmp);data=root/"data"
    red=root/"private-desert-label.png";blue=root/"private-ocean-label.png"
    Image.new("RGB",(900,680),(218,38,45)).save(red)
    Image.new("RGB",(900,680),(18,143,224)).save(blue)
    tone=root/"measurement-tone.wav"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","sine=frequency=440:duration=7","-af","volume=0.05",str(tone)],check=True)
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Handler);threading.Thread(target=gateway.serve_forever,daemon=True).start()
    app=subprocess.Popen([str(ROOT/"target/debug/edit-genjutsu")],env=dict(os.environ,EG_DATA=str(data),EG_PORT="17885",EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY="mock-key",EG_LLM_MODEL="mock-free"),stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state"))
    try:
        for _ in range(100):
            try:state();break
            except OSError:time.sleep(.1)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files([str(red),str(blue),str(tone)])
            page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===3",timeout=15000)
            page.locator("#provider").select_option("freellm")
            # 5 seconds is an API duration; the UI may offer a longer default.
            page.locator("#duration").evaluate("el=>{const o=new Option('5 sec','5');el.add(o);el.value='5'}")
            page.locator("#brief").fill("Synthetic creative test")
            assert not page.locator("#shareLabels").is_checked()
            page.locator("#run").click()
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=12",timeout=30000)
            snap=state();p=snap["project"];s=[c for c in p["clips"] if c["track"]=="Scenes"];m=[c for c in p["clips"] if c["track"]=="Media"];g=[c for c in p["clips"] if c["track"]=="Graphics"]
            assert [c["layout"] for c in s]==["hero","poster","editorial"]
            assert [c["style"] for c in s]==["ink","paper","ink"]
            assert [c["color"] for c in s]==["#40df90","#ff9555","#b5ec43"]
            assert s[1]["duration"]>2*s[0]["duration"]
            assert round(sum(c["duration"] for c in s)*30)==150
            assert [a["name"] for a in p["assets"][:2]]==[red.name,blue.name]
            assert [m[0]["asset_id"],m[1]["asset_id"],m[2]["style"]]==[p["assets"][1]["id"],p["assets"][0]["id"],"rings"]
            assert [c["text"] for c in g]==["OPEN","DETAIL","CLOSE"] and all(len(c["keyframes"])==6 for c in g)
            assert any("full scene/media frame coverage" in e["message"] for e in snap["events"])
            assert all(x not in requests[0] for x in [red.name,blue.name,p["assets"][0]["id"],p["assets"][0]["url"]])
            assert "asset_1" in requests[0] and "asset_2" in requests[0]
            def frame_at(t,path=None):
                page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",t)
                page.wait_for_timeout(450)
                raw=base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1])
                if path:path.write_bytes(raw)
                return Image.open(io.BytesIO(raw)).convert("RGB")
            def is_blue(c):return c[2]>175 and 85<c[1]<185 and c[0]<70
            def is_red(c):return c[0]>175 and c[1]<90 and c[2]<100
            def current_clip(id):return next(c for c in state()["project"]["clips"] if c["id"]==id)
            def wait_edit(id,key,value):
                for _ in range(50):
                    if current_clip(id)[key]==value:return
                    time.sleep(.1)
                raise AssertionError(current_clip(id))
            first=frame_at(.6,root/"hero.png");assert is_blue(first.getpixel((270,330))),first.getpixel((270,330))
            page.screenshot(path=str(root/"creative_workspace.png"))
            second=frame_at(2,root/"poster.png");assert is_red(second.getpixel((270,525))),second.getpixel((270,525))
            # Manual layout control changes the actual media placement, then undo.
            page.locator(f'.clip[data-id="{s[0]["id"]}"]').click()
            page.locator("#clipLayout").select_option("editorial");page.locator("#apply").click();wait_edit(s[0]["id"],"layout","editorial")
            edited=frame_at(.6);assert is_blue(edited.getpixel((270,530))) and not is_blue(edited.getpixel((270,320)))
            page.locator("#undo").click();wait_edit(s[0]["id"],"layout","hero")
            # Media picker swaps the actual source. Undo restores model choice.
            page.locator(f'.clip[data-id="{m[0]["id"]}"]').click()
            page.locator("#clipAsset").select_option("asset:"+p["assets"][0]["id"]);page.locator("#apply").click();wait_edit(m[0]["id"],"asset_id",p["assets"][0]["id"])
            assert is_red(frame_at(.6).getpixel((270,330)))
            page.locator("#undo").click();wait_edit(m[0]["id"],"asset_id",p["assets"][1]["id"])
            # Imported audio is editable; set gain and source in, preserving source bounds.
            voice=next(c for c in p["clips"] if c["track"]=="Voice")
            page.locator(f'.clip[data-id="{voice["id"]}"]').click()
            page.locator("#clipVolume").fill("0.4");page.locator("#clipSource").fill("1");page.locator("#apply").click();wait_edit(voice["id"],"volume",.4);wait_edit(voice["id"],"source_in",1)
            page.locator("#exportQuality").select_option("720p");started=time.monotonic();page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=120000)
            url=page.locator("#resultLink").get_attribute("href");assert url and url.endswith(".mp4")
            movie=data/url.lstrip("/")
            meta=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_name,width,height,nb_frames","-of","json",str(movie)]))
            v=next(s for s in meta["streams"] if s["codec_name"]=="h264");assert (v["width"],v["height"],int(v["nb_frames"]))==(720,1280,150)
            assert any(s["codec_name"]=="aac" for s in meta["streams"])
            subprocess.run(["ffmpeg","-v","error","-i",str(movie),"-f","null","-"],check=True)
            def rms(path, start):
                raw=subprocess.check_output(["ffmpeg","-v","error","-ss",str(start),"-i",str(path),"-t","2","-map","0:a:0","-ar","16000","-ac","1","-f","f32le","-"])
                samples=array.array("f");samples.frombytes(raw)
                return math.sqrt(sum(x*x for x in samples)/len(samples))
            ratio=rms(movie,1)/rms(tone,2)
            assert .30 < ratio < .55,("gain was not reflected in actual AAC",ratio)
            for label,t,coord,judge in [("hero_export",.6,(360,440),is_blue),("poster_export",2,(360,700),is_red)]:
                f=root/(label+".png");subprocess.run(["ffmpeg","-v","error","-ss",str(t),"-i",str(movie),"-frames:v","1","-threads","1",str(f)],check=True)
                pixel=Image.open(f).convert("RGB").getpixel(coord);assert judge(pixel),(label,pixel)
            elapsed=time.monotonic()-started
            # Explicit opt-in includes filenames, but rejects invented asset aliases
            # before the project is reset.
            before=state()["project"]
            page.locator("#shareLabels").check();page.locator("#run").click()
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelector('#status').textContent.includes('Invalid creative direction')",timeout=30000)
            assert red.name in requests[1] and blue.name in requests[1]
            assert before==state()["project"],"invalid plan changed project"
            assert not errors,errors
            print(f"PASS: model pacing/layout/theme/asset/sticker choices, privacy opt-in, invalid plan rollback, manual layout/asset/audio controls, two decoded media placements, 150 frames + AAC (gain ratio {ratio:.3f}), {elapsed:.1f}s; no JS errors",flush=True)
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True)
                for f in [root/"hero.png",root/"poster.png",root/"creative_workspace.png",root/"hero_export.png",root/"poster_export.png",movie]:shutil.copy2(f,out/f.name)
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10);gateway.shutdown()
