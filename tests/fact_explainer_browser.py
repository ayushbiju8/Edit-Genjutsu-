"""Actual native Wikidata research -> reviewed explainer -> browser export.

This opt-in live acceptance test sends ONLY explicit public entity/topic names
to the application's fixed Wikidata API. No remote model, private media or
client-authored fact pack. Native parser fixtures and UI/Canvas tests cover
deterministic offline behavior separately. Upstream unavailability is reported
as a test blocker, not a successful real-topic proof.

Set EG_TEST_BINARY, EG_CHROMIUM. Optional EG_FACT_TEST_LANDSCAPE=1 seeds a
valid empty 16:9 project before the same flow. Set EG_FACT_TEST_NARRATION=1
only with configured permitted local Piper binary and model.
"""
import base64,io,json,os,pathlib,subprocess,tempfile,time,urllib.error,urllib.request
import numpy as np
from PIL import Image
from playwright.sync_api import sync_playwright

REPO=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(REPO/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17982"));BASE=f"http://127.0.0.1:{PORT}"
ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-fact-explainer-live-"))
DATA=ROOT/"data";DATA.mkdir()
TOPIC=os.environ.get("EG_FACT_TEST_TOPIC","Eiffel Tower")
EXPECTED_Q=os.environ.get("EG_FACT_TEST_ENTITY_ID","Q243" if TOPIC=="Eiffel Tower" else "")
DURATION=int(os.environ.get("EG_FACT_TEST_DURATION","15"))
LANDSCAPE=os.environ.get("EG_FACT_TEST_LANDSCAPE")=="1"
PHOTOS=os.environ.get("EG_FACT_TEST_PHOTOS")=="1"
FAIL_NARRATE=os.environ.get("EG_FACT_TEST_NARRATION_FAILURE")=="1"
NARRATE=os.environ.get("EG_FACT_TEST_NARRATION")=="1" or FAIL_NARRATE
FPS=30;TOKEN=None
if LANDSCAPE:(DATA/"project.json").write_text(json.dumps(dict(revision=0,title="Untitled",duration=30,fps=FPS,width=1920,height=1080,brief="",clips=[],assets=[])))
def req(path,data=None,auth=True,context=True,raw=False):
    h={}
    if TOKEN and auth:h["X-EG-Token"]=TOKEN
    if TOKEN and context and path!="/api/state":h["X-EG-Project"]=state()["project_id"]
    if data is not None:h["Content-Type"]="application/json"
    with urllib.request.urlopen(urllib.request.Request(BASE+path,None if data is None else json.dumps(data).encode(),h),timeout=100) as r:
        return r.read() if raw else json.load(r)
def state():return req("/api/state")
def reject(path,data,statuses=(400,403,409,422),auth=True):
    try:req(path,data,auth=auth)
    except urllib.error.HTTPError as e:
        assert e.code in statuses,(path,e.code,e.read())
        return
    raise AssertionError(("unexpected success",path,data))
def tr(p,k):return sorted([c for c in p["clips"] if c["track"]==k],key=lambda c:c["start"])
def wait_job(page,before,expected_failed=False):
    seq=max([e["seq"] for e in before["events"]] or [0])
    for _ in range(600):
        page.wait_for_timeout(250);s=state()
        ev=[e for e in s["events"] if e["seq"]>seq]
        if ev and not s["running"]:break
    else:raise AssertionError("job timeout")
    assert any(e["phase"]=="failed" for e in ev)==expected_failed,ev
    page.wait_for_function("!document.querySelector('#run').disabled",timeout=600000)
    return s,ev
def display(fact):return str(fact["value"])+(f" {fact['unit']}" if fact.get("unit") else "")
def expected_cards(pack):
    return {f'{f["label"]}\n{display(f)}\nWikidata · {pack["entity_id"]}':f for f in pack["facts"]}
def preview(page,frame,small):
    page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",frame/FPS)
    page.wait_for_timeout(450)
    encoded=page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1]
    im=Image.open(io.BytesIO(base64.b64decode(encoded))).convert("RGB")
    return np.asarray(im.resize(small,Image.Resampling.LANCZOS),dtype=np.int16)
def run():
    global TOKEN
    env=dict(os.environ,EG_DATA=str(DATA),EG_PORT=str(PORT),EG_OPEN_BROWSER="0")
    # No real external model or credentials. Public Wikidata access is
    # bounded in the app; optional narration only the explicitly configured
    # native offline process.
    for k in ["EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY"]:
        env.pop(k,None)
    if FAIL_NARRATE:
        # Original deterministic local failure fixture, no model/audio
        # content generated, no remote service. Preserve configured real
        # model metadata solely to enable the local Piper option.
        failed_bin=ROOT/"failed-piper.sh";failed_bin.write_text("#!/bin/sh\nexit 23\n");failed_bin.chmod(0o700)
        assert env.get("EG_PIPER_MODEL")
        env["EG_PIPER_BIN"]=str(failed_bin)
    if not NARRATE:
        for k in ["EG_PIPER_BIN","EG_PIPER_MODEL","EG_PIPER_CONFIG"]:env.pop(k,None)
    log=(ROOT/"native.log").open("w");app=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
    try:
        for _ in range(160):
            try:TOKEN=req("/api/session",context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("native app unavailable")
        initial=state();context=dict(project_id=initial["project_id"],revision=initial["revision"])
        search=dict(topic=TOPIC,authorized=True,**context)
        reject("/api/topic-research/search",search,auth=False)
        reject("/api/topic-research/search",{**search,"authorized":False})
        reject("/api/topic-research/search",{**search,"revision":context["revision"]+1})
        reject("/api/topic-research/search",{**search,"topic":""})
        reject("/api/topic-research/resolve",dict(search_id="not-a-real-search",candidate_id="not-a-real-candidate",**context))
        payload=dict(provider="local",local_design="fact_explainer",duration=DURATION,brief=TOPIC)
        reject("/api/generate",payload)
        reject("/api/generate",{**payload,"topic_fact_pack_id":"fake-pack","fact_pack":{"label":"untrusted input","facts":[{"label":"fabricated","value":"999999"}]}})
        assert state()["project"]==initial["project"]
        print("native unauthorized, stale context, invalid lookup and fake client fact pack guards PASS",flush=True)
        # Real ambiguous public search; if the public index changes and no
        # longer has several matches, don't pretend to have tested that branch.
        ambiguous={"candidates":[]}
        if os.environ.get("EG_FACT_TEST_SKIP_AMBIGUITY")!="1":
            try:ambiguous=req("/api/topic-research/search",{**search,"topic":"Mercury"})
            except urllib.error.HTTPError as e:
                print("Mercury live ambiguity lookup unavailable",e.code,e.read().decode(errors="replace"),flush=True)
        ambiguity_checked=False
        if len(ambiguous["candidates"])>1 and not ambiguous.get("exact_match_id"):
            reject("/api/topic-research/resolve",dict(search_id=ambiguous["search_id"],**context));ambiguity_checked=True
        print("Mercury ambiguity:",len(ambiguous["candidates"]),"candidates; auto exact:",bool(ambiguous.get("exact_match_id")),"omitted choice rejected:",ambiguity_checked,flush=True)
        with sync_playwright() as pw:
            opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[];responses=[];jobs=[];source_responses=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
            page.on("response",lambda r:responses.append(r) if "/api/topic-research/" in r.url else None)
            page.on("response",lambda r:source_responses.append(r) if "/api/sources/" in r.url else None)
            page.on("request",lambda r:jobs.append(("request",r.url.rsplit("/",1)[-1],r.post_data_json)) if r.url in (BASE+"/api/export",BASE+"/api/voiceover/scenes") else None)
            page.on("response",lambda r:jobs.append(("response",r.url.rsplit("/",1)[-1],r.status)) if r.url in (BASE+"/api/export",BASE+"/api/voiceover/scenes") else None)
            page.goto(BASE);page.locator("#provider").select_option("local");page.locator("#duration").select_option(str(DURATION))
            if NARRATE:
                page.locator("#exportQuality").select_option("720p")
                page.locator("#autoExport").check()
            page.locator("#localDesign").select_option("fact_explainer")
            if not page.locator("#topicResearchDialog").is_visible():page.locator("#topicResearchButton").click()
            page.locator("#topicResearchQuery").fill(TOPIC)
            assert page.locator("#topicResearchSearch").is_disabled() and page.locator("#topicResearchGenerate").is_disabled()
            page.locator("#topicResearchAuthorize").check()
            # Replacing text resets permission before any outbound request.
            page.locator("#topicResearchQuery").fill(TOPIC+" ")
            assert not page.locator("#topicResearchAuthorize").is_checked()
            page.locator("#topicResearchQuery").fill(TOPIC);page.locator("#topicResearchAuthorize").check()
            with page.expect_response("**/api/topic-research/search",timeout=120000) as result:
                page.locator("#topicResearchSearch").click()
            r=result.value
            if not r.ok:raise RuntimeError(f"Live Wikidata lookup blocked: HTTP {r.status}: {r.text()}")
            found=r.json();assert r.request.post_data_json==search
            assert found["candidates"]
            exact=found.get("exact_match_id")
            matching=[c for c in found["candidates"] if c["label"].casefold()==TOPIC.casefold()]
            if len(matching)>1:
                assert not exact,("ambiguous exact labels auto-selected",matching)
                reject("/api/topic-research/resolve",dict(search_id=found["search_id"],**context));ambiguity_checked=True
            if exact:
                chosen=next(c for c in found["candidates"] if c["id"]==exact)
                assert chosen["label"].casefold()==TOPIC.casefold() and (not EXPECTED_Q or chosen["entity_id"]==EXPECTED_Q),chosen
            else:
                matches=[c for c in found["candidates"] if c["label"].casefold()==TOPIC.casefold() and (not EXPECTED_Q or c["entity_id"]==EXPECTED_Q)]
                assert len(matches)==1,("choose a more specific public fixture topic",found)
                chosen=matches[0]
                assert not page.locator("#topicResearchCandidates input:checked").count()
                page.locator(f'#topicResearchCandidates input[value="{chosen["id"]}"]').check()
                page.locator("#topicResearchResolve").click()
            # Unique exact name may resolve automatically. Await real server
            # response; manual selection is required for ambiguous names.
            for _ in range(500):
                page.wait_for_timeout(250)
                rr=next((x for x in responses if x.url.endswith("/api/topic-research/resolve")),None)
                if rr:break
            else:raise RuntimeError("native entity resolution unavailable")
            if not rr.ok:raise RuntimeError(f"Live Wikidata entity resolution blocked: HTTP {rr.status}: {rr.text()}")
            pack=rr.json()["fact_pack"]
            assert pack["entity_id"]==chosen["entity_id"] and pack["label"]==chosen["label"] and pack["license"]=="CC0"
            assert pack["facts"] and pack["entity_revision"]>0
            assert all(f.get("property_id","").startswith("P") and f.get("statement_id") and f.get("source_url") for f in pack["facts"]),pack
            assert not page.locator("#topicResearchGenerate").is_enabled()
            assert not page.locator("#topicResearchReview").is_checked()
            page.wait_for_selector("#topicResearchReview:visible")
            shown=page.locator("#topicResearchFacts").text_content()
            for f in pack["facts"]:assert f["label"] in shown and display(f) in shown,(f,shown)
            assert state()["project"]==initial["project"]
            page.screenshot(path=str(ROOT/"fact-review.png"))
            (ROOT/"pack.json").write_text(json.dumps(pack,indent=2))
            print("reviewed exact source",pack["entity_id"],pack["label"],"facts",[(f["label"],display(f)) for f in pack["facts"]],flush=True)
            if NARRATE:page.locator("#factAutoNarrate").check()
            else:assert page.locator("#factAutoNarrate").is_disabled()
            if PHOTOS:page.locator("#topicResearchPhotos").check()
            page.locator("#topicResearchReview").check();before=state()
            try:
                with page.expect_request("**/api/generate",timeout=220000 if PHOTOS else 30000) as gen:
                    page.locator("#topicResearchGenerate").click()
            except Exception:
                print("native review/visual workflow stopped:",page.locator("#topicResearchStatus").text_content(),flush=True)
                page.screenshot(path=str(ROOT/"fact-workflow-stopped.png"))
                raise
            actual=gen.value.post_data_json
            photo_assets=[]
            if PHOTOS:
                sr=next(x for x in source_responses if x.url.endswith("/api/sources/search"))
                assert sr.ok,(sr.status,sr.text())
                sdata=sr.json()
                assert sr.request.post_data_json==dict(query=pack["label"],project_id=context["project_id"],revision=context["revision"])
                valid={c["id"] for c in sdata["candidates"]};recommended=list(dict.fromkeys(i for i in sdata.get("recommended_ids",[]) if i in valid))[:3]
                if recommended:
                    imp=next(x for x in source_responses if x.url.endswith("/api/sources/import"));assert imp.ok
                    imported=imp.json();photo_assets=imported["assets"]
                    assert imp.request.post_data_json["ids"]==recommended
                    assert imported["revision"]==context["revision"]+1 and len(photo_assets)==len(recommended)
                    fresh=next(x for x in reversed(responses) if x.url.endswith("/api/topic-research/resolve")).json()
                    newpack=fresh["fact_pack"];assert fresh["revision"]==imported["revision"] and newpack["id"]!=pack["id"]
                    assert {k:v for k,v in newpack.items() if k not in ("id","retrieved_unix_seconds")}=={k:v for k,v in pack.items() if k not in ("id","retrieved_unix_seconds")}
                    pack=newpack;assert actual["visual_asset_ids"]==[a["id"] for a in photo_assets]
                    (ROOT/"pack.json").write_text(json.dumps(pack,indent=2))
                    (ROOT/"photos.json").write_text(json.dumps(photo_assets,indent=2))
                    print("native reviewed entity recommender/import/re-resolve exact scope",[(a["id"],a["source"]["title"],a["source"]["license"]) for a in photo_assets],flush=True)
                else:
                    assert not any(x.url.endswith("/api/sources/import") for x in source_responses)
                    assert not actual.get("visual_asset_ids")
                    print("LIVE no new eligible Commons photos recommended; truthful abstract fallback",flush=True)
            assert actual["provider"]=="local" and actual["local_design"]=="fact_explainer" and actual["topic_fact_pack_id"]==pack["id"]
            assert actual["brief"]==pack["label"] and actual["duration"]==DURATION
            assert "fact_pack" not in actual and "facts" not in actual
            done,events=wait_job(page,before)
            p=done["project"]
            if FAIL_NARRATE:
                for _ in range(500):
                    page.wait_for_timeout(250)
                    if any(k=="response" and route=="scenes" for k,route,_ in jobs):break
                else:raise RuntimeError("local failure fixture never invoked")
                page.wait_for_timeout(1200)
                assert any(k=="response" and route=="scenes" and code>=400 for k,route,code in jobs)
                assert not any(route=="export" for _,route,_ in jobs),jobs
                failed_p=state()["project"]
                assert failed_p.get("fact_research") and tr(failed_p,"Scenes") and not tr(failed_p,"Voice")
                assert page.locator("#resultLink").is_hidden() and page.locator("#export").is_enabled()
                assert not list((DATA/"exports").glob("*.mp4"))
                assert not errors and not outside,(errors,outside)
                (ROOT/"result.json").write_text(json.dumps(dict(pack=pack,narration_failure=True,jobs=jobs),indent=2))
                page.screenshot(path=str(ROOT/"fact-narration-failure.png"))
                print("PASS failed local Piper fixture preserves factual timeline, no Voice/no auto-export, manual export remains",ROOT,flush=True)
                browser.close();return
            if NARRATE:
                for _ in range(500):
                    page.wait_for_timeout(250)
                    p=state()["project"]
                    if tr(p,"Scenes") and len(tr(p,"Voice"))==len(tr(p,"Scenes")):break
                else:raise RuntimeError("configured local Piper did not complete all factual scene narration")
                page.wait_for_function("!document.querySelector('#export').disabled")
            scenes=tr(p,"Scenes");cards=[c for c in tr(p,"Graphics") if c["style"]=="fact_card"]
            assert p["title"]==pack["label"] and 0<p["duration"]<=DURATION and p["fps"]==FPS
            actual_duration=p["duration"];actual_frames=round(actual_duration*FPS)
            assert p.get("fact_research"),p
            assert (p["width"],p["height"])==((1920,1080) if LANDSCAPE else (1080,1920)),p
            assert scenes and scenes[0]["start"]==0 and abs(scenes[-1]["start"]+scenes[-1]["duration"]-actual_duration)<1e-6
            assert all(abs(a["start"]+a["duration"]-b["start"])<1e-6 for a,b in zip(scenes,scenes[1:]))
            expected=expected_cards(pack)
            assert cards and all(c["text"] in expected for c in cards),(cards,expected)
            assert len({c["text"] for c in cards})==len(cards)
            selected=[expected[c["text"]] for c in cards]
            assert p["fact_research"]=={**pack,"facts":selected}
            assert len(scenes)==len(cards)+1 and scenes[0]["narration"]==f'{pack["label"]}. Selected entries from Wikidata.'
            assert p["brief"]==f'Selected Wikidata entries for {pack["label"]}'
            for c in cards:
                f=expected[c["text"]];s=next(s for s in scenes if round(s["start"]*FPS)==round(c["start"]*FPS))
                assert c["start"]+c["duration"]<=s["start"]+s["duration"]+1e-6
                assert s.get("narration")==f'{f["label"]}: {display(f)}.',(c,s,f)
            # Root generator emits exact pack source values, not fabricated
            # assets/documents/numeric data. Narration scripts stay in Scenes.
            if photo_assets:
                used={c["asset_id"] for c in tr(p,"Media")};assert used=={a["id"] for a in photo_assets},used
                assert all(a["kind"]=="image" and a.get("source") and a["url"].startswith("/media/") for a in photo_assets)
            else:assert not any(a["kind"] in ("image","video") for a in p["assets"]),p["assets"]
            assert not any(c.get("graphic") for c in p["clips"]),p["clips"]
            voices=tr(p,"Voice")
            if NARRATE:
                assert voices and len(voices)==len(scenes)
                assert [v["text"] for v in voices]==[s["narration"] for s in scenes]
                assert all(v["start"]==s["start"] and v["duration"]<=s["duration"]+1e-6 for v,s in zip(voices,scenes))
                assert all(a.get("voiceover",{}).get("engine")=="piper" for a in p["assets"] if a["kind"]=="audio")
            else:assert not voices
            (ROOT/"project.json").write_text(json.dumps(p,indent=2));print("native factual cards and scene scripts",[(c["text"],c["start"],c["duration"]) for c in cards],flush=True)
            # Stale opaque ID cannot regenerate after the project mutation.
            reject("/api/generate",actual)
            assert state()["project"]==p
            small=(160,90) if LANDSCAPE else (90,160)
            # Exact native preview probes at entrance / settling for each
            # fact card; compare decoded frames against shared compositor.
            probes={}
            for c in cards:
                start=round(c["start"]*FPS)
                for offset in (1,9,21):
                    k=start+offset
                    if k<round((c["start"]+c["duration"])*FPS):probes[k]=preview(page,k,small)
            page.screenshot(path=str(ROOT/"fact-editor.png"))
            if not NARRATE:
                page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=600000)
            if NARRATE:
                voice_request=next(x[2] for x in jobs if x[:2]==("request","scenes"))
                assert voice_request["engine"]=="piper" and voice_request["cloud_consent"] is False
                completed=next(i for i,x in enumerate(jobs) if x[:2]==("response","scenes") and x[2]==200)
                exported=next(i for i,x in enumerate(jobs) if x[:2]==("request","export"))
                assert completed<exported,jobs
                print("native local Piper successful persistence before automatic export PASS",flush=True)
            mp4=DATA/page.locator("#resultLink").get_attribute("href").lstrip("/")
            subprocess.run(["ffmpeg","-v","error","-i",str(mp4),"-f","null","-"],check=True)
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(mp4)]))["streams"]
            v=next(s for s in info if s["codec_type"]=="video")
            assert (v["width"],v["height"],int(v["nb_frames"]))==((1280,720,actual_frames) if LANDSCAPE else (720,1280,actual_frames)),info
            assert any(s["codec_type"]=="audio" for s in info)==NARRATE,info
            if NARRATE:
                audio=subprocess.check_output(["ffmpeg","-v","error","-i",str(mp4),"-vn","-ac","1","-ar","16000","-f","s16le","pipe:1"])
                samples=np.frombuffer(audio,dtype="<i2").astype(np.float32)/32768
                assert len(samples)>=int((actual_duration-.15)*16000) and np.max(abs(samples))>.03
                for s in scenes:
                    a=round(s["start"]*16000);b=min(len(samples),round((s["start"]+s["duration"])*16000))
                    assert float(np.sqrt(np.mean(samples[a:b]**2)))>.005,(s,"silent narrated beat")
                print("decoded auto-export local narration RMS",float(np.sqrt(np.mean(samples**2))),flush=True)
            raw=subprocess.check_output(["ffmpeg","-v","error","-i",str(mp4),"-an","-vf",f"scale={small[0]}:{small[1]}:flags=area","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"])
            frames=np.frombuffer(raw,np.uint8).reshape(-1,small[1],small[0],3)
            assert len(frames)==actual_frames
            metrics=[]
            for k,im in probes.items():
                got=frames[k].astype(np.int16);err=float(np.mean(abs(got-im)))
                assert err<15,(k,err)
                metrics.append(dict(frame=k,preview_decode_mae=err))
            for c in cards:
                a=round(c["start"]*FPS)+1;b=a+20
                if b not in probes:continue
                h,w=small[1],small[0];region=lambda image:image[round(.52*h):round(.87*h),round(.14*w):round(.86*w)].astype(np.int16)
                diff=float(np.mean(abs(region(frames[a])-region(frames[b]))))
                assert diff>1,(c,diff)
                metrics.append(dict(card=c["text"],entrance_region_mae=diff))
            href=page.locator("#sourceExportLink").get_attribute("href")
            assert href
            credits=req(href,raw=True).decode()
            assert pack["source_url"] in credits and pack["data_url"] in credits and pack["entity_id"] in credits and "CC0" in credits
            for c in cards:
                source=expected[c["text"]]
                assert source["label"] in credits and display(source) in credits
                for url in source.get("reference_urls",[]):assert url in credits,(url,credits)
            for a in photo_assets:
                src=a["source"];assert all(src[k] in credits for k in ("title","author","page","license_url")),credits
            (ROOT/"credits.txt").write_text(credits)
            (ROOT/"export-path.txt").write_text(str(mp4))
            (ROOT/"result.json").write_text(json.dumps(dict(search=found,pack=pack,metrics=metrics,ambiguity_checked=ambiguity_checked,frames=len(frames),narration=NARRATE,jobs=jobs,photo_assets=photo_assets,requested_duration=DURATION,actual_duration=actual_duration),indent=2))
            print("actual decoded native export metrics",metrics,flush=True)
            if not NARRATE:
                # Atomic fact generation is one genuine undo entry; exact
                # redo restores the reviewed pack and all editable clips.
                rev=state()["revision"];page.locator("#undo").click()
                page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=rev+1)
                reverted=state()["project"];without_revision=lambda q:{k:v for k,v in q.items() if k!="revision"}
                if photo_assets:
                    assert not reverted["clips"] and not reverted.get("fact_research") and reverted["assets"]==photo_assets
                else:assert without_revision(reverted)==without_revision(initial["project"])
                rev=state()["revision"];page.locator("#redo").click()
                page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=rev+1)
                assert without_revision(state()["project"])==without_revision(p)
                print("native factual composition exact one-step undo/redo PASS",flush=True)
            # Native ordinary local generation after factual mode resets
            # research metadata, does not inadvertently reuse the old pack.
            page.locator("#autoExport").uncheck();page.locator("#localDesign").select_option("classic");page.locator("#brief").fill("Original generic first. Second. Third.")
            before=state()
            with page.expect_request("**/api/generate") as ordinary_req:page.locator("#run").click()
            assert not ordinary_req.value.post_data_json.get("topic_fact_pack_id")
            ordinary,_=wait_job(page,before);assert not ordinary["project"].get("fact_research")
            assert not errors and not outside,(errors,outside)
            browser.close()
        print("PASS actual public-topic reviewed native fact explainer, decode, stale pack, credits and ordinary reset",ROOT,flush=True)
    finally:app.terminate();app.wait(timeout=10);log.close()
if __name__=="__main__":run()
