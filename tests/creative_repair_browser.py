"""Actual one-change Improve edit workflow with deterministic original media.
User selects a distinct imported still, verifies native pixels/export, undoes.
No external model, semantic inference, downloaded media, or fake edit events.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request,urllib.error,uuid
from PIL import Image
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=os.environ.get("EG_TEST_PORT","17979");BASE=f"http://127.0.0.1:{PORT}"
with tempfile.TemporaryDirectory(prefix="eg-creative-repair-") as tmp:
    root=pathlib.Path(tmp);data=root/"data"
    red=root/"original-red.png";blue=root/"original-blue.png";green=root/"original-green.png";tone=root/"original-tone.wav"
    for f,color in [(red,(215,35,30)),(blue,(24,55,220)),(green,(30,215,80))]:
        Image.new("RGB",(540,960),color).save(f)
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","sine=f=430:d=4","-af","volume=0.02",str(tone)],check=True)
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=PORT),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None):
        headers={} if body is None else {"X-EG-Token":token,"Content-Type":"application/json"}
        payload=None if body is None else json.dumps(body).encode()
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,payload,headers),timeout=30))
    def state():return req("/api/state")
    def edit(c):return req("/api/edit",{"revision":state()["project"]["revision"],"command":c})
    def reject(path,body,code):
        try:req(path,body);raise AssertionError("expected rejection")
        except urllib.error.HTTPError as e:assert e.code==code,(e.code,e.read())
    def clip(track,start,dur,**kw):return dict(id=uuid.uuid4().hex,track=track,start=start,duration=dur,motion="none",**kw)
    def without_revision(p):return {k:v for k,v in p.items() if k!="revision"}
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
            errors=[];outbound=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outbound.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files([str(red),str(blue),str(green),str(tone)])
            for _ in range(120):
                if len(state()["project"]["assets"])==4:break
                page.wait_for_timeout(100)
            else:raise AssertionError("asset imports incomplete")
            ids={x["name"]:x["id"] for x in state()["project"]["assets"]}
            edit({"op":"reset","title":"Repeated original","duration":4,"brief":"Synthetic fixture"})
            media_ids=[]
            for i in range(4):
                edit({"op":"add","clip":clip("Scenes",i,1,presentation="clean",layout="hero",style="ink",text="Keep these words")})
                c=clip("Media",i,1,asset_id=ids[red.name],style="media",effects={"fit":"contain","frame":False})
                edit({"op":"add","clip":c});media_ids.append(c["id"])
            edit({"op":"add","clip":clip("Music",0,4,asset_id=ids[tone.name],volume=.3)})
            edit({"op":"add","clip":clip("Captions",2,1,text="Fixture facts remain unchanged")})
            before=state();p=before["project"];context={"project_id":before["project_id"],"revision":p["revision"]}
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ') && !document.querySelector('#improveEdit').disabled",arg=p["revision"],timeout=20000)
            # Real UI initial image is red at the target beat.
            page.locator("#scrub").evaluate("(el)=>{el.value=1.5;el.dispatchEvent(new Event('input'))}")
            page.wait_for_function("()=>{let c=document.querySelector('#canvas'),p=c.getContext('2d').getImageData(c.width/2,c.height/2,1,1).data;return p[0]>150&&p[2]<90}")
            page.locator("#improveEdit").click()
            page.wait_for_selector("#repairContent .repair-choice")
            assert page.locator("#repairApply").is_disabled()
            assert "100.0% → 75.0%" in page.locator("#repairContent").text_content()
            assert "4.0s → 2.0s" in page.locator("#repairContent").text_content()
            assert page.locator("#repairContent input[type=radio]").count()==2
            assert state()["project"]==p # Preview is genuinely read-only.
            review=req("/api/creative-repair/preview",context)["review"]["suggestion"]
            assert review["clip_id"]==media_ids[1] and review["fit"]=="contain"
            assert {a["asset_id"] for a in review["choices"]}=={ids[blue.name],ids[green.name]}
            valid=dict(context,clip_id=review["clip_id"],asset_id=ids[blue.name])
            # Both endpoints are owner-authenticated; no token means no review
            # of private assets and no mutation.
            for path,body in [("/api/creative-repair/preview",context),("/api/creative-repair/apply",valid)]:
                try:
                    urllib.request.urlopen(urllib.request.Request(BASE+path,json.dumps(body).encode(),{"Content-Type":"application/json"}),timeout=10)
                    raise AssertionError("missing token accepted")
                except urllib.error.HTTPError as e: assert e.code==403,(e.code,e.read())
            reject("/api/creative-repair/apply",dict(valid,clip_id=media_ids[0]),400)
            reject("/api/creative-repair/apply",dict(valid,asset_id=ids[red.name]),400)
            reject("/api/creative-repair/apply",dict(valid,asset_id=ids[tone.name]),400)
            reject("/api/creative-repair/apply",dict(valid,revision=p["revision"]-1),409)
            assert state()["project"]==p
            page.locator(f'#repairContent input[value="{ids[blue.name]}"]').check()
            with page.expect_response("**/api/creative-repair/apply") as applied:
                page.locator("#repairApply").click()
            assert applied.value.ok,applied.value.text()
            result=applied.value.json();assert result["revision"]==p["revision"]+1
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ') && !document.querySelector('#creativeRepairDialog').open",arg=result["revision"],timeout=20000)
            changed=state();expected=json.loads(json.dumps(p));expected["revision"]+=1
            next(c for c in expected["clips"] if c["id"]==review["clip_id"])["asset_id"]=ids[blue.name]
            assert changed["project"]==expected # Asset list, source credits, timing, text, audio all untouched.
            assert result["after"]["dominant_still_pct"]==75
            assert result["after"]["longest_base_still_hold_seconds"]==2
            assert any(e["worker"]=="Assets" and e.get("target")==review["clip_id"] and "user-selected Creative review" in e["message"] for e in changed["events"])
            assert any(e["worker"]=="QA" and "100.0% → 75.0%" in e["message"] for e in changed["events"])
            reject("/api/creative-repair/apply",valid,409) # Cannot replay a stale plan.
            page.wait_for_function("()=>{let c=document.querySelector('#canvas'),p=c.getContext('2d').getImageData(c.width/2,c.height/2,1,1).data;return p[2]>150&&p[0]<90}",timeout=15000)
            # Native export observes the same measured repair, not merely stored fields.
            page.locator("#exportQuality").select_option("720p")
            with page.expect_response(lambda r: "/finish" in r.url and "/api/export/" in r.url,timeout=240000) as finish:
                with page.expect_response(lambda r:r.url==BASE+"/api/export" and r.request.method=="POST",timeout=15000) as started:page.locator("#export").click()
                assert started.value.ok,started.value.text()
            out=finish.value.json();assert finish.value.ok,out
            m=out["creative_review"]["metrics"];assert m["dominant_base_still_pct"]==75 and m["longest_base_still_hold_seconds"]==2
            assert out["frames"]==120
            actual=data/out["url"].lstrip("/")
            assert actual.exists()
            # Verify the decoded native MP4 itself contains the chosen image at
            # the actual replacement beat (not only the preview or metadata).
            def rgb_at(t):
                output=subprocess.check_output(["ffmpeg","-v","error","-ss",str(t),"-i",str(actual),"-vf","crop=2:2:360:640","-frames:v","1","-f","rawvideo","-pix_fmt","rgb24","-threads","1","-"])
                assert len(output)==12
                return tuple(sum(output[k::3])/4 for k in range(3))
            p0,p1,p2=rgb_at(.5),rgb_at(1.5),rgb_at(2.5)
            assert p0[0]>150 and p0[2]<90,(p0,p1,p2)
            assert p1[2]>150 and p1[0]<90,(p0,p1,p2)
            assert p2[0]>150 and p2[2]<90,(p0,p1,p2)
            print("Decoded center RGB before/chosen/after",p0,p1,p2)
            page.wait_for_function("!document.querySelector('#undo').disabled",timeout=15000)
            page.locator("#undo").click()
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ')",arg=result["revision"]+1,timeout=20000)
            restored=state()["project"];assert without_revision(restored)==without_revision(p)
            # A different active project cannot be edited using the previous project context.
            req("/api/projects",{"label":"Separate project"})
            reject("/api/creative-repair/preview",context,409)
            assert not state()["project"]["clips"]
            assert not errors,errors
            assert not outbound,outbound
            print("PASS: real Improve edit UI, explicit choice, exact 100→75% dominance and 4→2s hold, native blue source pixels/export, one undo, stale/cross-project rejection")
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
