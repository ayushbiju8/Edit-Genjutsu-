"""Actual native Improve edit photo-motion batch, export and undo.
Original synthetic images/audio only, no model or remote calls.
"""
import json,os,pathlib,subprocess,tempfile,time,urllib.request,urllib.error,uuid
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=os.environ.get("EG_TEST_PORT","17993");BASE=f"http://127.0.0.1:{PORT}"
def original(path,colors):
    im=Image.new("RGB",(1200,800));d=ImageDraw.Draw(im)
    for y in range(0,800,40):
        for x in range(0,1200,40):
            d.rectangle((x,y,x+39,y+39),fill=colors[(x//40+y//40)%2])
    d.rectangle((490,270,710,530),fill="#eaf1de");d.rectangle((550,330,650,470),fill="#7d4c62");im.save(path)
with tempfile.TemporaryDirectory(prefix="eg-auto-polish-") as tmp:
    root=pathlib.Path(tmp);data=root/"data"
    one=root/"original-photo-one.png";two=root/"original-photo-two.png";tone=root/"original-tone.wav"
    original(one,("#e3b05a","#508ca0"));original(two,("#e8b7e1","#224866"))
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","sine=f=430:d=8","-af","volume=0.02",str(tone)],check=True)
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=PORT),stdout=subprocess.DEVNULL)
    token=""
    def req(path,body=None,auth=True):
        headers={} if body is None else {"Content-Type":"application/json",**({"X-EG-Token":token} if auth else {})}
        return json.load(urllib.request.urlopen(urllib.request.Request(BASE+path,None if body is None else json.dumps(body).encode(),headers),timeout=30))
    def state():return req("/api/state")
    def edit(c):return req("/api/edit",{"revision":state()["project"]["revision"],"command":c})
    def reject(path,body,code,auth=True):
        try:req(path,body,auth);raise AssertionError("expected rejection")
        except urllib.error.HTTPError as e:assert e.code==code,(e.code,e.read())
    def clip(track,start,dur,**kw):return dict(id=uuid.uuid4().hex,track=track,start=start,duration=dur,motion="none",**kw)
    def clean(p):return {k:v for k,v in p.items() if k!="revision"}
    def decoded(out):
        path=data/out["url"].lstrip("/")
        assert path.exists()
        raw=subprocess.check_output(["ffmpeg","-v","error","-threads","2","-i",str(path),"-vf","scale=64:114,format=gray","-an","-pix_fmt","gray","-f","rawvideo","-"])
        n=64*114
        assert len(raw)==240*n,len(raw)
        return [raw[k:k+n] for k in range(0,len(raw),n)]
    def mad(a,b):return sum(abs(x-y) for x,y in zip(a,b))/len(a)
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
            page.locator("#import").set_input_files([str(one),str(two),str(tone)])
            for _ in range(120):
                if len(state()["project"]["assets"])==3:break
                page.wait_for_timeout(100)
            else:raise AssertionError("asset import incomplete")
            ids={a["name"]:a["id"] for a in state()["project"]["assets"]}
            edit({"op":"reset","title":"Static original photo edit","duration":8,"brief":"Original synthetic fixture"})
            media_ids=[]
            for start,f in [(0,one),(4,two)]:
                edit({"op":"add","clip":clip("Scenes",start,4,presentation="cinema",layout="hero",style="ink",text="Original title")})
                c=clip("Media",start,4,style="media",asset_id=ids[f.name],effects={"fit":"cover","frame":False})
                edit({"op":"add","clip":c});media_ids.append(c["id"])
            edit({"op":"add","clip":clip("Music",0,8,asset_id=ids[tone.name],volume=.3)})
            edit({"op":"add","clip":clip("Captions",0,2,text="Original caption")})
            before=state();project=before["project"];context={"project_id":before["project_id"],"revision":project["revision"]}
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ') && !document.querySelector('#improveEdit').disabled",arg=project["revision"],timeout=20000)
            def export():
                page.wait_for_function("!document.querySelector('#export').disabled",timeout=20000)
                page.locator("#exportQuality").select_option("720p")
                with page.expect_response(lambda r:"/finish" in r.url and "/api/export/" in r.url,timeout=240000) as finish:
                    page.locator("#export").click()
                assert finish.value.ok,finish.value.text()
                out=finish.value.json();assert out["frames"]==240
                page.wait_for_function("!document.querySelector('#export').disabled",timeout=20000)
                return out
            base=export();assert base["creative_review"]["metrics"]["longest_unanimated_base_still_hold_seconds"]==4
            page.locator("#improveEdit").click()
            page.wait_for_selector("#repairMotionSection")
            assert page.locator("#repairMotionApply").is_disabled()
            assert "4.0s → 0.0s" in page.locator("#repairMotionContent").inner_text()
            assert state()["project"]==project
            plan=req("/api/creative-repair/preview",context)["motion_review"]["plan"]
            assert [t["clip_id"] for t in plan["targets"]]==media_ids
            payload=dict(context,authorized=True,plan=plan)
            path="/api/creative-repair/apply-motion"
            reject(path,payload,403,False)
            reject(path,dict(payload,authorized=False),400)
            reject(path,dict(payload,revision=project["revision"]-1),409)
            invalid=json.loads(json.dumps(payload));invalid["plan"]["targets"][0]["end_scale"]=2
            reject(path,invalid,400)
            assert state()["project"]==project
            page.locator("#repairMotionConsent").check()
            with page.expect_response("**/api/creative-repair/apply-motion") as applied:page.locator("#repairMotionApply").click()
            assert applied.value.ok,applied.value.text();result=applied.value.json()
            assert result["revision"]==project["revision"]+1
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ') && !document.querySelector('#creativeRepairDialog').open",arg=result["revision"],timeout=20000)
            after=state();restored=json.loads(json.dumps(after["project"]))
            for target in plan["targets"]:
                changed=next(c for c in restored["clips"] if c["id"]==target["clip_id"])
                assert len(changed["keyframes"])==2
                assert [(k["property"],k["frame"],k["value"]) for k in changed["keyframes"]]==[("scale",0,1.0),("scale",119,1.06)]
                changed["keyframes"]=[]
            assert clean(restored)==clean(project)
            committed=[e for e in after["events"] if e["worker"]=="Motion" and e["phase"]=="committed" and "center push" in e["message"]]
            assert {e["target"] for e in committed}==set(media_ids) and len(committed)==2
            assert any(e["worker"]=="QA" and "4.0s → 0.0s" in e["message"] for e in after["events"])
            reject(path,payload,409)
            final=export();assert final["creative_review"]["metrics"]["longest_unanimated_base_still_hold_seconds"]==0
            rawbefore=decoded(base);rawafter=decoded(final)
            # compare within second shot, without caption activity/transition.
            before_mad=mad(rawbefore[120],rawbefore[239])
            after_mad=mad(rawafter[120],rawafter[239])
            assert before_mad<1 and after_mad>5,(before_mad,after_mad)
            # Native audit sees real changed pixels, not just added motion fields.
            assert final["quality"]["motion"]["mean_change_gray_255"]>base["quality"]["motion"]["mean_change_gray_255"]
            page.wait_for_function("!document.querySelector('#undo').disabled",timeout=15000)
            page.locator("#undo").click()
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.startsWith('r'+r+' ')",arg=result["revision"]+1,timeout=20000)
            assert clean(state()["project"])==clean(project)
            assert not errors,errors;assert not outbound,outbound
            print(json.dumps({"status":"PASS","before_hold":4,"after_hold":0,"original_source_count":2,"native_motion_events":len(committed),"decoded_frames_each":240,"before_second_shot_first_last_MAE":before_mad,"after_second_shot_first_last_MAE":after_mad,"before_audit":base["quality"]["motion"],"after_audit":final["quality"]["motion"],"one_undo":True,"authorization_and_stale_rejected":True}))
            browser.close()
    finally:app.terminate();app.wait(timeout=10)
