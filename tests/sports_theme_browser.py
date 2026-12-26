"""One-action local Sports theme, optional full authorized capture and exact facts.
Fixture defaults to synthetic values and a generated full landscape test image;
set EG_SPORTS_FIXTURE to an authorized structured snapshot for the real dataset.
No live provider, network lookup or game artwork is used by this test.
"""
import base64,copy,io,json,os,pathlib,subprocess,tempfile,time,urllib.request,urllib.error
from PIL import Image,ImageDraw
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/release/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17971"));BASE=f"http://127.0.0.1:{PORT}"
fixture=pathlib.Path(os.environ.get("EG_SPORTS_FIXTURE",str(ROOT/"tests/fixtures/sports_synthetic.json")))
dataset=json.loads(fixture.read_text())
smart=bool(dataset.get("trained_builds"))
if smart:
 for v in dataset["trained_builds"].values():
  for key in ["level","max_level","manager_name","manager_playstyle","manager_rating","skill_fx_on","condition","stamina_percent","capture_sha256"]:v.setdefault(key,None)
  v.setdefault("stat_bonuses",{});v.setdefault("manager_proficiencies",{});v.setdefault("boosters",[])
with tempfile.TemporaryDirectory(prefix="eg-sports-theme-") as tmp:
    root=pathlib.Path(tmp);data=root/"data";capture=root/"original-full-context.png"
    colors=[(220,38,45),(30,180,72),(44,80,225),(234,193,32)]
    im=Image.new("RGB",(960,540));draw=ImageDraw.Draw(im)
    for i,(x,y) in enumerate([(0,0),(480,0),(0,270),(480,270)]):draw.rectangle((x,y,x+479,y+269),fill=colors[i])
    im.save(capture)
    app=subprocess.Popen([BIN],env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    try:
        def get(path):
            with urllib.request.urlopen(BASE+path,timeout=5) as r:return json.load(r)
        for _ in range(100):
            try:s=get("/api/session");break
            except OSError:time.sleep(.1)
        else:raise AssertionError("service unavailable")
        pid=get("/api/state")["project_id"]
        def state():return get("/api/state")
        def project():return state()["project"]
        def req(path,payload):
            with urllib.request.urlopen(urllib.request.Request(BASE+path,json.dumps(payload).encode(),{"Content-Type":"application/json","X-EG-Token":s["token"],"X-EG-Project":pid}),timeout=10) as r:return json.load(r)
        def wait_idle(before):
            for _ in range(800):
                st=state();events=[e for e in st["events"] if e["seq"]>before]
                if events and not st["running"]:return st,events
                time.sleep(.1)
            raise AssertionError("sports workers never reached idle")
        def seq():return max((e["seq"] for e in state()["events"]),default=0)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            b=pw.chromium.launch(headless=True,args=args,**({"executable_path":os.environ["EG_CHROMIUM"]} if os.environ.get("EG_CHROMIUM") else {}))
            page=b.new_page(viewport={"width":1440,"height":900});errors=[];external=[]
            page.on("pageerror",lambda e:errors.append(str(e)));page.on("request",lambda r:external.append(r.url) if not r.url.startswith(BASE) else None)
            page.goto(BASE);page.wait_for_selector("#localDesign")
            page.locator("#import").set_input_files(str(capture));page.wait_for_function("document.querySelectorAll('.asset-card img').length===1")
            asset=project()["assets"][0];first=dataset["cards"][0]
            page.locator("#localDesign").select_option("sports");page.wait_for_selector("#sportsDatasetDialog[open]")
            assert page.locator("#duration").input_value()=="45"
            page.locator("#sportsDatasetFile").set_input_files({"name":"dataset.json","mimeType":"application/json","buffer":json.dumps(dataset).encode()});page.wait_for_function("document.querySelectorAll('#sportsMediaMap select').length>0")
            page.locator(f'select[data-sports-player="{first["efhub_id"]}"]').select_option(asset["id"])
            page.locator("#sportsApplyDataset").click()
            assert "Confirm" in page.locator("#sportsDatasetStatus").text_content() and page.locator("#sportsDatasetDialog").evaluate("d=>d.open")
            page.locator("#sportsMediaConfirm").check();page.locator("#sportsApplyDataset").click()
            assert page.locator("#sportsDatasetDialog").evaluate("d=>!d.open")
            # Real fixture uses 30 secs / 10 scenes, smaller fixture 30 secs.
            # Optional exact minimum speeds controlled CI without bypassing Rust.
            groups={}
            for c in dataset["cards"]:groups[c["role"]]=groups.get(c["role"],0)+1
            n=len(dataset["cards"])+2+int(len(dataset["cards"])<10 and any(2<=v<=4 for v in groups.values()))
            duration=max(15,n*3) if os.environ.get("EG_TEST_MIN_DURATION") else max(30,n*3)
            page.locator("#duration").evaluate("(e,v)=>{if(!Array.from(e.options).some(o=>o.value===String(v)))e.add(new Option(v+' sec',String(v)));e.value=String(v)}",duration)
            before=seq();page.locator("#run").click();st,events=wait_idle(before)
            assert not any(e["phase"]=="failed" for e in events),events[-4:]
            p=st["project"];assert p.get("sports_build_mode","base")==("smart" if smart else "base");assert p["sports_dataset"]==dataset and p["sports_media"]=={first["efhub_id"]:asset["id"]}
            scenes=sorted((c for c in p["clips"] if c["track"]=="Scenes"),key=lambda c:c["start"])
            assert len(scenes)==n and all(c["presentation"]=="clean" and c["narration"] for c in scenes)
            assert scenes[0]["transition"]["kind"]=="cut" and scenes[1]["transition"]["kind"]=="wipe_left" and scenes[-1]["transition"]["kind"]=="split_reveal"
            assert all(abs(a["start"]+a["duration"]-b["start"])<1e-7 for a,b in zip(scenes,scenes[1:]))
            assert abs(scenes[-1]["start"]+scenes[-1]["duration"]-duration)<1e-7
            medias=[c for c in p["clips"] if c["track"]=="Media"]
            assert len(medias)==1 and medias[0]["asset_id"]==asset["id"]
            assert medias[0]["effects"]["fit"]=="contain" and medias[0]["effects"]["inset"]=={"x":.04,"y":.145,"width":.92,"height":.34}
            assert all(medias[0]["effects"][k]==1 for k in ["brightness","saturation","contrast"]) and medias[0]["effects"]["blur"]==0
            graphics=[c for c in p["clips"] if c.get("diagram")]
            assert len(graphics)>=n+len(dataset["cards"])
            assert len([e for e in events if e["worker"]=="Motion" and e["phase"]=="committed" and e.get("target")])==len(graphics)
            role_stats=[c for c in graphics if c["text"]==first["name"]+" · Stats"][0]
            assert role_stats["keyframes"][0]["property"]=="scale" and role_stats["keyframes"][-1]["value"]>1
            assert any(q.get("reveal_style")=="wipe" for q in role_stats["diagram"]["primitives"])
            header=[c for c in graphics if c["text"]==first["name"]+" · Full capture frame"][0]
            assert str(dataset["trained_builds"][first["efhub_id"]]["display_ovr"] if smart else first["base_ovr"]) in [q["text"] for q in header["diagram"]["primitives"]]
            assert role_stats["diagram"]["primitives"][0]["text"].startswith("SMART ATTRIBUTES" if smart else "BASE ATTRIBUTES")
            # Editable native user data layer, undo exactly restores snapshot.
            page.wait_for_selector(f'.clip[data-id="{role_stats["id"]}"]')
            page.locator(f'.clip[data-id="{role_stats["id"]}"]').click()
            page.locator("#diagramPrimitive").select_option("0")
            page.locator("#diagram_fill").fill("#e6e6e6");page.locator("#apply").click()
            page.wait_for_timeout(750);assert next(c for c in project()["clips"] if c["id"]==role_stats["id"])["diagram"]["primitives"][0]["fill"]=="#e6e6e6"
            page.locator("#undo").click();page.wait_for_timeout(600)
            assert next(c for c in project()["clips"] if c["id"]==role_stats["id"])==role_stats
            # Verify reopening retains facts, mapping, and original user screenshot.
            page.reload();page.wait_for_selector(f'.clip[data-id="{header["id"]}"]')
            assert page.locator("#localDesign").input_value()=="sports"
            def preview(t):
                page.locator("#scrub").evaluate("(e,t)=>{e.value=t;e.dispatchEvent(new Event('input'))}",t);page.wait_for_timeout(550)
                raw=base64.b64decode(page.locator("#canvas").evaluate("e=>e.toDataURL('image/png')").split(",")[1])
                return Image.open(io.BytesIO(raw)).convert("RGB")
            def near(image,x,y,expected,tol=15):
                px=image.getpixel((int(image.width*x),int(image.height*y)));assert max(abs(a-b) for a,b in zip(px,expected))<=tol,(x,y,px,expected)
            sample_time=medias[0]["start"]+medias[0]["duration"]*.65
            # Four source corners and all quadrants must remain visible in
            # the inset (no cropping, tint, or isolated artwork extraction).
            preview_image=preview(sample_time)
            for (x,y),color in zip([(.1,.18),(.9,.18),(.1,.41),(.9,.41)],colors):near(preview_image,x,y,color)
            print(f"PASS actual local Sports selector/import/mapping confirmation, {n} exact scenes and {len(graphics)} Motion commits, editable facts/narration, undo/reload and complete full-source preview",flush=True)
            page.locator("#exportQuality").select_option("720p")
            with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=600000) as res:
                page.locator("#export").click()
            result=res.value.json();assert res.value.ok,result
            page.wait_for_selector("#resultLink:not([hidden])")
            video=data/result["url"].lstrip("/");assert video.is_file() and result["frames"]==duration*30
            assert result["credits_url"]
            credits=(data/result["credits_url"].lstrip("/")).read_text()
            assert all(c["url"] in credits for c in dataset["cards"]) and ("selected overlay: observed smart" if smart else "boosters off") in credits.lower() and "User explicitly mapped local full" in credits
            frame=round(sample_time*30);png=root/"decoded.png"
            subprocess.run(["ffmpeg","-v","error","-i",str(video),"-vf",f"select=eq(n\\,{frame})","-frames:v","1","-threads","1","-y",str(png)],check=True)
            decoded=Image.open(png).convert("RGB");assert decoded.size==(720,1280)
            for (x,y),color in zip([(.1,.18),(.9,.18),(.1,.41),(.9,.41)],colors):near(decoded,x,y,color,25)
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True);decoded.save(out/"mapped_full_capture_decoded.png");preview_image.save(out/"mapped_full_capture_preview.png")
                # Native neutral next card preview, if available.
                if len(dataset["cards"])>1:preview(scenes[2]["start"]+scenes[2]["duration"]*.8).save(out/"original_neutral_card_preview.png")
                preview(scenes[-1]["start"]+scenes[-1]["duration"]*.8).save(out/"conditional_role_matrix_preview.png")
            # Unsupported/mismatched data rejected before existing project changes.
            old=project()
            payload={"brief":"sports","provider":"local","local_design":"sports","duration":duration,"sports_dataset":copy.deepcopy(dataset),"sports_build_mode":"smart" if smart else "base"}
            for change in ["stat","source","map","confirm"]+(["incomplete_smart","bad_points"] if smart else []):
                bad=copy.deepcopy(payload)
                if change=="stat":bad["sports_dataset"]["cards"][0]["speed"]=121
                elif change=="source":bad["sports_dataset"]["cards"][0]["url"]="https://invalid.example/player"
                elif change=="map":bad["sports_media"]={"999999":asset["id"]};bad["sports_media_confirmed"]=True
                elif change=="incomplete_smart":bad["sports_dataset"]["trained_builds"].pop(first["efhub_id"])
                elif change=="bad_points":bad["sports_dataset"]["trained_builds"][first["efhub_id"]]["points_used"]-=1
                else:bad["sports_media"]={first["efhub_id"]:asset["id"]}
                try:req("/api/generate",bad);raise AssertionError("invalid sports input was accepted")
                except urllib.error.HTTPError as e:assert e.code==400,e.code
                assert project()==old
            assert not errors and not external,(errors,external)
            print(f"PASS strict actual {result['frames']}-frame 720p export, decoded full-capture corners, durable source credits, invalid stats/source/map/unconfirmed input rejected atomically, zero JS/external requests",flush=True)
            b.close()
    finally:app.terminate();app.wait(10)
