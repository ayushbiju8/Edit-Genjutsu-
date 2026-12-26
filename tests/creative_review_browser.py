"""Actual UI and native decoded export diagnostic regression, original fixtures.
No external provider, downloaded media, or subjective aesthetic assertions.
"""
import os,json,pathlib,subprocess,tempfile,time,urllib.request,uuid
from PIL import Image, ImageDraw
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=os.environ.get("EG_TEST_PORT","17976");BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-creative-review-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";a=root/"original-a.png";b=root/"original-b.png";v=root/"original-moving.webm"
    for path,fg,bg in [(a,(50,230,90),(45,10,50)),(b,(220,90,20),(30,80,150))]:
        im=Image.new("RGB",(540,960),bg);d=ImageDraw.Draw(im)
        for k in range(0,960,80):d.rectangle((110,k+15,420,k+45),fill=fg)
        im.save(path)
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","testsrc2=s=270x480:r=30:d=1","-c:v","libvpx","-threads","2","-deadline","realtime","-cpu-used","6",str(v)],check=True)
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=PORT),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None):
        headers={} if body is None else {"X-EG-Token":token,"Content-Type":"application/json"}
        payload=None if body is None else json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,payload,headers),timeout=30))
    def state():return req("/api/state")
    def edit(c):return req("/api/edit",{"revision":state()["project"]["revision"],"command":c})
    def clip(track,start,dur,**kw):return dict(id=uuid.uuid4().hex,track=track,start=start,duration=dur,motion="none",**kw)
    try:
        for _ in range(100):
            try:token=req("/api/session")["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("server startup")
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt);page=browser.new_page(viewport={"width":1366,"height":768})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files([str(a),str(b),str(v)])
            for _ in range(100):
                if len(state()["project"]["assets"])==3:break
                page.wait_for_timeout(100)
            else:raise AssertionError("asset imports incomplete")
            ids={x["name"]:x["id"] for x in state()["project"]["assets"]}
            # Real local generation emits diagnostic QA advice through genuine worker event.
            page.locator("#duration").evaluate("el=>{el.add(new Option('5 sec','5'));el.value='5'}")
            page.locator("#brief").fill("Original A. Original B. Practice. Finish.")
            page.locator("#provider").select_option("local");page.locator("#run").click()
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=12",timeout=30000)
            assert any(e["worker"]=="QA" and "Creative review (advisory)" in e["message"] for e in state()["events"])
            results=[]
            for varied in [False,True]:
                edit({"op":"reset","title":"Varied" if varied else "Repeated","duration":4,"brief":"Synthetic fixture"})
                for i in range(4):
                    scene=clip("Scenes",i,1,presentation="clean",layout="hero",style="ink",text="Not displayed in Clean")
                    if varied and i==2:scene["transition"]={"kind":"dip_black","frames":3}
                    edit({"op":"add","clip":scene})
                    aid=([ids[a.name],ids[v.name],ids[b.name],ids[a.name]][i] if varied else ids[a.name])
                    edit({"op":"add","clip":clip("Media",i,1,asset_id=aid,style="media",effects={"fit":"contain","frame":False})})
                current=state()["project"]
                page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ') && document.querySelectorAll('.clip').length===8 && !document.querySelector('#export').disabled",arg=current["revision"],timeout=20000)
                print("Exporting",current["title"],"at revision",current["revision"],flush=True)
                page.locator("#exportQuality").select_option("720p")
                with page.expect_response(lambda r: "/finish" in r.url and "/api/export/" in r.url,timeout=240000) as response:
                    with page.expect_response(lambda r:r.url==BASE+"/api/export" and r.request.method=="POST",timeout=15000) as started:
                        page.locator("#export").click()
                    assert started.value.ok,started.value.text()
                result=response.value.json();assert response.value.ok,result
                page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=10000)
                review=result["creative_review"];m=review["metrics"];motion=result["quality"]["motion"]
                assert result["frames"]==120 and review["status"]=="measured"
                assert m["scene_changes"]==3 and m["scene_midpoints"]==4
                if varied:
                    assert m["distinct_base_imports"]==3 and m["base_source_switches"]==3
                    assert m["scheduled_base_video_pct"]==25 and m["dominant_base_still_pct"]==50
                    assert len(review["dips"])==1
                    assert motion["mean_change_gray_255"]>results[0]["quality"]["motion"]["mean_change_gray_255"]+1
                else:
                    assert m["distinct_base_imports"]==1 and m["base_source_switches"]==0
                    assert m["dominant_base_still_pct"]==100 and m["longest_unanimated_base_still_hold_seconds"]==4
                    assert any(x["code"]=="dominant_still" for x in review["advisories"])
                    assert motion["longest_low_change_span_seconds"]>=2.5
                    assert any("low-change span" in x for x in result["decoded_advisories"])
                assert any(e["worker"]=="QA" and "Creative review (advisory)" in e["message"] for e in state()["events"])
                page.locator("#creativeReview summary").click()
                assert "Distinct imported base sources" in page.locator("#creativeReview").text_content()
                assert "not an aesthetic score" in page.locator("#creativeReview").text_content()
                assert "Decoded median gray change" in page.locator("#creativeReview").text_content()
                # Advisory never blocks the actual file and never edits the project.
                assert result["url"].endswith(".mp4") and (data/result["url"].lstrip("/")).is_file()
                results.append(result)
                print("PASS export",current["title"],"review",m["distinct_base_imports"],"sources, decoded",motion,flush=True)
            print("PASS: actual local QA events, 4s repeated still vs varied source/video exports, decoded sample change, planned dip, read-only real UI review")
            print(json.dumps([{ "timeline":r["creative_review"]["metrics"],"decoded":r["quality"]["motion"]} for r in results]))
            assert not errors,errors
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
