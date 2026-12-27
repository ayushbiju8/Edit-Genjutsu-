"""Actual local reviewed Data Story: JSON import, native generation, preview,
strict browser export, source provenance, validation/atomic undo/restart.

All figures are original fictional QA measurements, not real product data.
The one HTTPS URL field tests attribution only; the app must never fetch it.
No provider/model key, network access, source assets, or manual timeline is
required. A generated unrelated local image checks that no unreviewed footage
is picked automatically. Optional explicitly configured local Piper narration:
EG_DATA_STORY_NARRATION=1 EG_PIPER_BIN=... EG_PIPER_MODEL=....

EG_TEST_BINARY=... EG_CHROMIUM=... python tests/data_story_browser.py
EG_TEST_PORT defaults to 17996. EG_TEST_OUTPUT is an optional evidence dir.
"""
import base64
import copy
import http.server
import io
import json
import os
import pathlib
import re
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
import wave

import numpy as np
from PIL import Image, ImageDraw
from playwright.sync_api import sync_playwright

REPO=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(REPO/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17996"))
BASE=f"http://127.0.0.1:{PORT}"
ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-data-story-native-"))
DATA=ROOT/"data"
DATA.mkdir()
FPS=30
REQUESTED=45
NARRATE=os.environ.get("EG_DATA_STORY_NARRATION")=="1"
WARNING_EXPORT=os.environ.get("EG_DATA_STORY_CREDITS_WARNING")=="1"
PACK={
    "title":"Synthetic lab",
    "metric":"Output",
    "unit":"units/s",
    "as_of":"2026-12-01",
    "rows":[
        {"label":"Bench A","value":25.25,"source_title":"Synthetic A","source_url":"https://www.iana.org/domains/reserved"},
        {"label":"Bench B","value":50.5,"source_title":"Synthetic B"},
        {"label":"Bench C","value":100.75,"source_title":"Synthetic C"},
    ],
}
TOKEN=None
external_backend=[]
class RejectProxy(http.server.BaseHTTPRequestHandler):
    # Deliberately never forwards or logs private payloads.
    def blocked(self):
        external_backend.append(self.command)
        self.send_response(403)
        self.end_headers()
    do_CONNECT=do_GET=do_POST=do_PUT=do_HEAD=do_PATCH=do_DELETE=blocked
    def log_message(self,*args):pass

def req(path,body=None,auth=True,project=None,include_context=True,raw=False):
    headers={}
    if TOKEN and auth:headers["X-EG-Token"]=TOKEN
    if include_context and path not in ("/api/state","/api/session"):
        pid=project if project is not None else state()["project_id"]
        headers["X-EG-Project"]=pid
    if body is not None:headers["Content-Type"]="application/json"
    data=None if body is None else json.dumps(body,ensure_ascii=False).encode("utf-8")
    with urllib.request.urlopen(urllib.request.Request(BASE+path,data,headers),timeout=40) as r:
        return r.read() if raw else json.load(r)

def state():return req("/api/state")
def track(p,name):return sorted((c for c in p["clips"] if c["track"]==name),key=lambda c:c["start"])
def same_without_rev(a,b):return {k:v for k,v in a.items() if k!="revision"}=={k:v for k,v in b.items() if k!="revision"}
def normalized_pack(p):
    # Optional source_url/as_of absence and null retain the same plain data.
    p=copy.deepcopy(p)
    if p.get("as_of") is None:p.pop("as_of",None)
    for row in p["rows"]:
        if row.get("source_url") is None:row.pop("source_url",None)
    return p
def number(value):return f"{value:.2f}".rstrip("0").rstrip(".")
def expected_cards():
    return {f'{r["label"]}\n{number(r["value"])} {PACK["unit"]}\nUser-supplied · Source: {r["source_title"]}' for r in PACK["rows"]}

def wait_for_revision(page,rev):
    page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=rev,timeout=20000)
    assert state()["revision"]==rev

def wait_job(page,before,timeout=120):
    seq=max((e["seq"] for e in before["events"]),default=0)
    deadline=time.monotonic()+timeout
    while time.monotonic()<deadline:
        page.wait_for_timeout(150)
        s=state()
        ev=[e for e in s["events"] if e["seq"]>seq]
        if ev and not s["running"]:
            assert not any(e["phase"]=="failed" for e in ev),ev[-12:]
            assert any(e["worker"]=="QA" and e["phase"]=="done" for e in ev),ev[-12:]
            return s,ev
    raise AssertionError("Native Data Story generation timed out")

def payload(s,**kwargs):
    out={"provider":"local","local_design":"data_story","brief":PACK["title"],"duration":REQUESTED,
        "data_story":copy.deepcopy(PACK),"data_story_confirmed":True,
        "data_story_project_id":s["project_id"],"data_story_revision":s["revision"]}
    out.update(kwargs)
    return out

def reject(p,s,why,**kwargs):
    try:req("/api/generate",p,**kwargs)
    except urllib.error.HTTPError as e:
        assert e.code in (400,401,403,409,422),(why,e.code,e.read().decode(errors="replace"))
    else:raise AssertionError(("Invalid generation accepted",why))
    now=state()
    assert not now["running"] and now["project"]==s["project"],(why,"rejected request mutated project")

def verify_guards(s):
    p=payload(s)
    reject(p,s,"no token",auth=False)
    reject(p,s,"no active project header",include_context=False)
    reject(p,s,"stale project header",project="0"*32)
    reject({**p,"data_story_confirmed":False},s,"not reviewed")
    reject({k:v for k,v in p.items() if k!="data_story_confirmed"},s,"missing review")
    reject({k:v for k,v in p.items() if k!="data_story"},s,"missing data")
    reject({**p,"local_design":"classic"},s,"wrong mode")
    reject({**p,"provider":"freellm"},s,"provider mode mismatch")
    reject({**p,"data_story_revision":s["revision"]+1},s,"wrong revision")
    reject({k:v for k,v in p.items() if k!="data_story_revision"},s,"missing revision")
    reject({**p,"data_story_project_id":"0"*32},s,"wrong project id")
    reject({k:v for k,v in p.items() if k!="data_story_project_id"},s,"missing project id")
    reject({**p,"share_asset_labels":True},s,"unexpected external label sharing")
    reject({**p,"reference_authorized":True},s,"incompatible reference scope")
    reject({**p,"visual_asset_ids":["0"*32]},s,"unreviewed visuals")
    reject({**p,"duration":5},s,"insufficient reading duration")
    variants={
        "negative number":lambda d:d["rows"][0].update(value=-.01),
        "overflow":lambda d:d["rows"][0].update(value=1e9+1),
        "overprecision":lambda d:d["rows"][0].update(value=1.001),
        "string number":lambda d:d["rows"][0].update(value="42"),
        "duplicate labels":lambda d:d["rows"][1].update(label=d["rows"][0]["label"].lower()),
        "empty source":lambda d:d["rows"][0].update(source_title=" "),
        "control label":lambda d:d["rows"][0].update(label="Bad\nLabel"),
        "bidi source":lambda d:d["rows"][0].update(source_title="Bad\u202e"),
        "long title":lambda d:d.update(title="x"*43),
        "unknown field":lambda d:d.update(hidden_instruction="not data"),
        "unknown row field":lambda d:d["rows"][0].update(other_unit="fake"),
        "single row":lambda d:d.update(rows=d["rows"][:1]),
        "too many rows":lambda d:d.update(rows=d["rows"]+[{"label":"extra1","value":1,"source_title":"QA"},{"label":"extra2","value":2,"source_title":"QA"}]),
        "blank unit":lambda d:d.update(unit=""),
        "bad percentage":lambda d:d.update(unit="%"),
        "insecure source URL":lambda d:d["rows"][0].update(source_url="http://www.iana.org/domains/reserved"),
        "local source URL":lambda d:d["rows"][0].update(source_url="https://127.0.0.1/secret"),
        "credentialed URL":lambda d:d["rows"][0].update(source_url="https://user:pass@www.iana.org/domains/reserved"),
        "file source":lambda d:d["rows"][0].update(source_url="file:///etc/passwd"),
    }
    for why,mutate in variants.items():
        bad=payload(s);mutate(bad["data_story"]);reject(bad,s,why)
    print("Native Data Story confirmation, scope, stale context, duration and malformed data guards PASS",flush=True)

def preview(page,frame):
    page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",frame/FPS)
    page.wait_for_timeout(350)
    img=page.locator("#canvas").evaluate("e=>e.toDataURL('image/png')").split(",",1)[1]
    return Image.open(io.BytesIO(base64.b64decode(img))).convert("RGB")

def check_chart_geometry(page,c,t):
    # Read the real canvas renderer's text-fitting/transform and chosen palette;
    # derive expected bar proportions independently from the reviewed data.
    return page.evaluate("""async ({c,t,fps})=>{
      const g=await import('/graphics.mjs'), ctx=document.querySelector('#canvas').getContext('2d');
      const layout=g.portraitLayout(ctx,c,c.graphic),tr=g.cardTransform(c,t,fps);
      return {tr,mode:layout.mode,plotTop:layout.plotTop,
        rowGeometry:layout.mode==='rows'?g.portraitRowGeometry(c.graphic,layout):null,legible:layout.legible,
        colors:c.graphic.theme==='paper'?['#337b79',g.readableAccent(c.color,'#f8f1e3')]:['#4acec8',g.readableAccent(c.color,'#171f2a')]};
    }""",{"c":c,"t":t,"fps":FPS})

def bar_heights(img,c,geom,tol=5):
    assert geom["legible"],geom
    tr=geom["tr"]
    assert abs(tr["rotation"])<1e-7 and tr["alpha"]>.99,tr
    scale=tr["scale"]
    items=c["graphic"]["items"];maximum=max(x["value"] for x in items)
    left,right=-255,348
    slot=(right-left)/len(items)
    top=-590+(geom.get("plotTop") or 365);base=310
    plot=base-top
    rgb=lambda s:tuple(int(s[k:k+2],16) for k in (1,3,5))
    low,hi=map(rgb,geom["colors"])
    vals=[]
    a=np.asarray(img,dtype=np.int16)
    if geom.get("mode")=="rows":
        row_geometry=geom["rowGeometry"]
        assert len(row_geometry["bars"])==len(items)
        left,right=row_geometry["left"],row_geometry["right"]
        x0=round((tr["x"]+scale*left)*img.width/1080)
        x1=round((tr["x"]+scale*right)*img.width/1080)
        for item,bar in zip(items,row_geometry["bars"]):
            color=np.array(hi if item["value"]==maximum else low,dtype=np.int16)
            y=round((tr["y"]+scale*(bar["y"]+bar["height"]/2))*img.height/1920)
            mask=np.max(abs(a[y,x0:x1]-color),axis=1)<=tol
            measured=int(mask.sum())
            expected=(item["value"]/maximum if maximum else 0)*(right-left)*scale*img.width/1080
            if expected>5:
                actual=np.flatnonzero(mask)
                assert actual.size>0 and actual[0]<=5,("bar does not begin at common zero",item,actual[:3])
            vals.append({"label":item["label"],"value":item["value"],"pixels":measured,"expected":expected})
            assert abs(measured-expected)<=max(6,expected*.028),(img.size,vals)
        return vals
    for i,item in enumerate(items):
        color=np.array(hi if item["value"]==maximum else low,dtype=np.int16)
        x=round((tr["x"]+scale*(left+slot*(i+.5)))*img.width/1080)
        y0=round((tr["y"]+scale*top)*img.height/1920)
        y1=round((tr["y"]+scale*base)*img.height/1920)
        measured=int((np.max(abs(a[y0:y1,x]-color),axis=1)<=tol).sum())
        expected=(item["value"]/maximum)*plot*scale*img.height/1920
        vals.append({"label":item["label"],"value":item["value"],"pixels":measured,"expected":expected})
        assert abs(measured-expected)<=max(6,expected*.028),(img.size,vals)
    return vals

def verify_timeline(p,before):
    assert p["title"]==PACK["title"] and p["fps"]==FPS and (p["width"],p["height"])==(1080,1920),p
    assert normalized_pack(p["data_story"])==PACK,p.get("data_story")
    assert not any(p.get(k) for k in ("fact_research","sports_dataset","reference_edit")),p
    assert all(not c["asset_id"] for c in track(p,"Media")),"Unreviewed image was selected"
    assert [a for a in p["assets"] if a["kind"]!="audio"]==before["assets"],"Local unrelated assets not preserved"
    scenes=track(p,"Scenes");cards=[c for c in track(p,"Graphics") if c["style"]=="fact_card"]
    chart=[c for c in track(p,"Graphics") if c.get("graphic") and c["graphic"]["kind"]=="comparison"]
    assert len(chart)==1 and len(scenes)==len(PACK["rows"])+2,(scenes,chart)
    assert len(cards)==len(PACK["rows"])+1,(len(cards),cards)
    assert {c["text"] for c in cards[1:]}==expected_cards(),cards
    assert PACK["title"] in cards[0]["text"] and PACK["metric"] in cards[0]["text"] and "unverified" in cards[0]["text"].lower()
    assert PACK["as_of"] in cards[0]["text"]
    c=chart[0];g=c["graphic"]
    assert g["layout"]=="portrait_columns" and g["items"]==[{"label":r["label"],"value":r["value"]} for r in PACK["rows"]],g
    assert g["unit"]==PACK["unit"] and "unverified" in g["source"].lower() and PACK["metric"] in c["text"],c
    assert "source" in g["source"].lower()
    assert round(p["duration"]*FPS)>0 and p["duration"]<=REQUESTED and abs(round(p["duration"]*FPS)-p["duration"]*FPS)<1e-6
    frame=0
    for s in scenes:
        assert abs(round(s["start"]*FPS)-s["start"]*FPS)<1e-6 and abs(round(s["duration"]*FPS)-s["duration"]*FPS)<1e-6
        assert frame==round(s["start"]*FPS) and s["duration"]>0
        assert s.get("narration") and s["presentation"]=="clean",s
        frame+=round(s["duration"]*FPS)
    assert frame==round(p["duration"]*FPS)
    assert "not independently verified" in scenes[0]["narration"].lower()
    for s,r in zip(scenes[1:-1],PACK["rows"]):
        expected=f'{r["label"]}: {number(r["value"])} {PACK["unit"]}. Supplied source: {r["source_title"]}.'
        assert s["narration"]==expected,(s["narration"],expected)
    assert scenes[-1]["narration"]==f'{PACK["metric"]} in {PACK["unit"]}. User-supplied comparison.'
    return scenes,cards,c

def check_audio(p,scenes,mp4,report):
    audit=report["audio_quality"]
    assert audit["scheduled_audible_audio"]==NARRATE,audit
    voices=track(p,"Voice")
    if not NARRATE:
        assert not voices
        return []
    assert len(voices)==len(scenes)
    assert audit["at_or_above_full_scale_samples"]==0 and audit["sample_peak_linear"]<1 and abs(audit["duration_delta_seconds"])<.15,audit
    decoded=np.frombuffer(subprocess.check_output(["ffmpeg","-v","error","-i",str(mp4),"-vn","-ac","1","-ar","16000","-f","s16le","pipe:1"]),dtype="<i2").astype(np.float64)
    checks=[]
    for s,v in zip(scenes,voices):
        assert v["text"]==s["narration"] and abs(v["start"]-s["start"])<1e-6 and v["duration"]<=s["duration"]+1e-6
        asset=next(a for a in p["assets"] if a["id"]==v["asset_id"])
        meta=asset["voiceover"];assert meta["engine"]=="piper" and meta["synthetic"]
        audio_path=DATA/asset["url"].lstrip("/")
        original=np.frombuffer(subprocess.check_output(["ffmpeg","-v","error","-i",str(audio_path),"-vn","-ac","1","-ar","16000","-f","s16le","pipe:1"]),dtype="<i2").astype(np.float64)
        start=round(v["start"]*16000)
        count=min(len(original),round(v["duration"]*16000),len(decoded)-start)
        assert count>2000
        y=decoded[start:start+count];x=original[:count]
        rms=float(np.sqrt(np.mean(y*y))/32768)
        assert rms>.005
        # Millisecond frame quantization can shift a cue by a few samples.
        # Measure every integer lag within 1 ms (not a coarse step grid),
        # and compare actual AAC/PCM waveform shape after alignment.
        correlations=[]
        for lag in range(-16,17):
            if lag<0:xx=x[-lag:];yy=y[:len(xx)]
            elif lag>0:yy=y[lag:];xx=x[:len(yy)]
            else:xx=x;yy=y
            norm=float(np.sqrt(np.sum(xx*xx)*np.sum(yy*yy)))
            if norm>0:correlations.append((float(np.sum(xx*yy)/norm),lag))
        corr,lag=max(correlations)
        assert corr>.94,(s["text"],corr,lag,rms)
        checks.append({"script":v["text"],"rms":rms,"waveform_best_corr":corr,"lag_samples_at_16khz":lag})
    return checks

def run():
    global TOKEN
    proxy=http.server.ThreadingHTTPServer(("127.0.0.1",0),RejectProxy)
    proxy.daemon_threads=True
    thread=threading.Thread(target=proxy.serve_forever,daemon=True);thread.start()
    url=f"http://127.0.0.1:{proxy.server_address[1]}"
    env=dict(os.environ,EG_DATA=str(DATA),EG_PORT=str(PORT),EG_OPEN_BROWSER="0",HTTP_PROXY=url,HTTPS_PROXY=url,ALL_PROXY=url,
        http_proxy=url,https_proxy=url,all_proxy=url,NO_PROXY="127.0.0.1,localhost",no_proxy="127.0.0.1,localhost")
    for k in ["EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY"]:
        env.pop(k,None)
    if not NARRATE:
        for k in ["EG_PIPER_BIN","EG_PIPER_MODEL","EG_PIPER_CONFIG"]:env.pop(k,None)
    else:assert env.get("EG_PIPER_BIN") and env.get("EG_PIPER_MODEL"),"Explicitly configured local Piper required"
    log=(ROOT/"native.log").open("w")
    app=None
    def start():
        global TOKEN
        nonlocal app
        app=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
        for _ in range(200):
            try:TOKEN=req("/api/session",include_context=False)["token"];return
            except OSError:time.sleep(.1)
        raise RuntimeError("Native app unavailable")
    def stop():
        nonlocal app
        if app:
            app.terminate()
            try:app.wait(timeout=10)
            except subprocess.TimeoutExpired:app.kill();app.wait()
            app=None
    try:
        # Separate original empty landscape workspace: the same reviewed
        # payload must refuse unsupported orientation without mutating it.
        landscape=ROOT/"landscape"
        landscape.mkdir()
        (landscape/"project.json").write_text(json.dumps(dict(revision=0,title="Synthetic landscape",duration=30,
            fps=FPS,width=1920,height=1080,brief="",clips=[],assets=[])))
        env["EG_DATA"]=str(landscape)
        start()
        landscape_state=state()
        assert (landscape_state["project"]["width"],landscape_state["project"]["height"])==(1920,1080)
        reject(payload(landscape_state),landscape_state,"portrait-only theme")
        stop()
        env["EG_DATA"]=str(DATA)
        start()
        first=state()
        verify_guards(first)
        fixture=ROOT/"synthetic-data.json";fixture.write_text(json.dumps(PACK,indent=2))
        unrelated=ROOT/"unreviewed-image.png"
        im=Image.new("RGB",(160,90),(222,25,110));ImageDraw.Draw(im).rectangle((80,0,159,89),fill=(32,222,85));im.save(unrelated)
        with sync_playwright() as pw:
            flags=["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS")=="1":flags.append("--single-process")
            opts={"headless":True,"args":flags}
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts)
            page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[];jobs=[];finish=[];voice_responses=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
            page.on("request",lambda r:jobs.append(("request",r.url.rsplit("/",1)[-1],r.post_data_json)) if r.url in (BASE+"/api/export",BASE+"/api/voiceover/scenes") else None)
            page.on("response",lambda r:jobs.append(("response",r.url.rsplit("/",1)[-1],r.status)) if r.url in (BASE+"/api/export",BASE+"/api/voiceover/scenes") else None)
            page.on("response",lambda r:finish.append(r) if "/api/export/" in r.url and "/finish" in r.url else None)
            page.on("response",lambda r:voice_responses.append(r) if r.url==BASE+"/api/voiceover/scenes" else None)
            page.goto(BASE)
            page.wait_for_function("document.querySelector('#projectPicker').value.length===32")
            page.locator("#import").set_input_files(str(unrelated))
            page.wait_for_function("document.querySelectorAll('.asset-card img').length===1")
            page.locator("#provider").select_option("local")
            page.locator("#duration").select_option(str(REQUESTED))
            page.locator("#exportQuality").select_option("720p")
            if NARRATE:page.locator("#autoExport").check()
            page.locator("#localDesign").select_option("data_story")
            if not page.locator("#dataStoryDialog").is_visible():page.locator("#dataStoryButton").click()
            assert page.locator("#dataStoryGenerate").is_disabled()
            page.locator("#dataStoryImport").set_input_files(str(fixture))
            page.wait_for_function("document.querySelectorAll('#dataStoryRows .data-story-row').length===3")
            assert page.locator("#dataStoryTitle").input_value()==PACK["title"]
            assert page.locator("#dataStoryMetric").input_value()==PACK["metric"]
            assert page.locator("#dataStoryUnit").input_value()==PACK["unit"]
            assert page.locator("#dataStoryAsOf").input_value()==PACK["as_of"]
            for i,r in enumerate(PACK["rows"]):
                row=page.locator("#dataStoryRows .data-story-row").nth(i)
                assert row.locator(".data-row-label").input_value()==r["label"]
                assert float(row.locator(".data-row-value").input_value())==r["value"]
                assert row.locator(".data-row-source-title").input_value()==r["source_title"]
                assert row.locator(".data-row-source-url").input_value()==r.get("source_url","")
            assert not page.locator("#dataStoryReview").is_checked() and page.locator("#dataStoryGenerate").is_disabled()
            page.locator("#dataStoryReview").check()
            assert page.locator("#dataStoryGenerate").is_enabled()
            # Editing an accepted fact must invalidate the exact review.
            value=page.locator("#dataStoryRows .data-row-value").nth(0)
            value.fill("25.50")
            assert not page.locator("#dataStoryReview").is_checked() and page.locator("#dataStoryGenerate").is_disabled()
            value.fill("25.25");page.locator("#dataStoryReview").check()
            stale=state();project=stale["project"]
            # Same content, new real project revision. No hand-built timeline.
            req("/api/edit",{"revision":stale["revision"],"command":{"op":"reset","title":project["title"],"brief":project["brief"],"duration":project["duration"]}})
            wait_for_revision(page,stale["revision"]+1)
            assert not page.locator("#dataStoryReview").is_checked() and page.locator("#dataStoryGenerate").is_disabled()
            current=state();reject(payload(stale),current,"previously reviewed revision became stale")
            if not page.locator("#dataStoryDialog").is_visible():page.locator("#dataStoryButton").click()
            page.locator("#dataStoryImport").set_input_files(str(fixture))
            page.wait_for_function("document.querySelectorAll('#dataStoryRows .data-story-row').length===3")
            page.locator("#dataStoryReview").check()
            if NARRATE:
                page.wait_for_function("!document.querySelector('#dataAutoNarrate').disabled")
                page.locator("#dataAutoNarrate").check()
            before=state()
            page.screenshot(path=str(ROOT/"data-review.png"))
            with page.expect_response("**/api/generate",timeout=30000) as triggered:
                page.locator("#dataStoryGenerate").click()
            assert triggered.value.ok,triggered.value.text()
            actual=triggered.value.request.post_data_json
            assert actual["provider"]=="local" and actual["local_design"]=="data_story" and actual["data_story_confirmed"] is True,actual
            assert actual["data_story_project_id"]==before["project_id"] and actual["data_story_revision"]==before["revision"],actual
            assert normalized_pack(actual["data_story"])==PACK,actual
            assert not any(actual.get(k) for k in ("audio_roles","topic_fact_pack_id","reference_asset_id","reference_authorized","visual_asset_ids","sports_dataset","skill_selections","share_asset_labels")),actual
            generated,events=wait_job(page,before)
            p=generated["project"]
            assert p["revision"]==before["revision"]+1,("Data Story is one atomic revision",p["revision"],before["revision"])
            scenes,cards,chart=verify_timeline(p,before["project"])
            initial_narrated_report=None
            if NARRATE:
                deadline=time.monotonic()+600
                sent=time.monotonic()
                while time.monotonic()<deadline:
                    if voice_responses and not voice_responses[-1].ok:
                        page.screenshot(path=str(ROOT/"narration-failed.png"))
                        raise AssertionError(("Native local batch narration failed",voice_responses[-1].status,voice_responses[-1].text(),jobs))
                    if not page.locator("#resultLink").is_hidden():break
                    if finish and not finish[-1].ok:
                        raise AssertionError(("Native narrated export failed",finish[-1].text()))
                    if not any(x[:2]==("request","scenes") for x in jobs) and time.monotonic()-sent>30:
                        page.screenshot(path=str(ROOT/"narration-not-started.png"))
                        raise AssertionError(("Native narration never requested",state()["events"][-15:],jobs))
                    page.wait_for_timeout(250)
                else:raise AssertionError(("Narrated export timed out",jobs,state()["events"][-15:]))
                assert finish and finish[-1].ok,finish[-1].text()
                initial_narrated_report=finish[-1].json()
                p=state()["project"]
                assert p["revision"]==before["revision"]+2
                scenes,cards,chart=verify_timeline(p,before["project"])
                assert len(track(p,"Voice"))==len(scenes)
                voice_request=next(x[2] for x in jobs if x[:2]==("request","scenes"))
                assert voice_request["engine"]=="piper" and not voice_request["cloud_consent"]
                complete=next(i for i,x in enumerate(jobs) if x[:2]==("response","scenes") and x[2]==200)
                exported=next(i for i,x in enumerate(jobs) if x[:2]==("request","export"))
                assert complete<exported,jobs
            else:
                assert not track(p,"Voice")
            page.wait_for_selector(f'.clip[data-id="{chart["id"]}"]')
            assert page.locator("#refine").is_disabled()
            reviewed=state()
            try:req("/api/revise",{"project_id":reviewed["project_id"],"revision":reviewed["revision"],
                "provider":"local","brief":"Change one supplied number"})
            except urllib.error.HTTPError as e:assert e.code in (400,403,409,422)
            else:raise AssertionError("Generic Refine accepted source-bound Data Story")
            assert state()["project"]==reviewed["project"]
            # Native card is editable in the inspector; review exact rows and
            # one additional edit+Undo, then verify generation's own Undo.
            page.locator(f'.clip[data-id="{chart["id"]}"]').click()
            page.wait_for_selector("#motionCard:not([hidden])")
            assert page.locator("#graphicLayout").input_value()=="portrait_columns"
            assert page.locator("#graphicUnit").input_value()==PACK["unit"]
            for i,r in enumerate(PACK["rows"]):
                assert page.locator(f"#graphicLabel{i}").input_value()==r["label"]
                assert float(page.locator(f"#graphicValue{i}").input_value())==r["value"]
            page.locator("#graphicValue0").fill("35.25")
            rev=state()["revision"];page.locator("#apply").click();wait_for_revision(page,rev+1)
            changed=next(c for c in track(state()["project"],"Graphics") if c["id"]==chart["id"])
            assert changed["graphic"]["items"][0]["value"]==35.25 and normalized_pack(state()["project"]["data_story"])==PACK
            if WARNING_EXPORT:
                # Separate optional complete native export of changed user
                # values; original reviewed data must remain and credits warn.
                page.wait_for_function("!document.querySelector('#export').disabled")
                page.locator("#exportQuality").select_option("720p")
                with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=600000) as stale_render:
                    page.locator("#export").click()
                assert stale_render.value.ok,stale_render.value.text()
                stale_report=stale_render.value.json()
                warning=(DATA/stale_report["credits_url"].lstrip("/")).read_text()
                assert "warning" in warning.lower() and "25.25" in warning and "35.25" not in warning,warning
                (ROOT/"edited-credits-warning.txt").write_text(warning)
                print("Native edited chart mismatch credits WARN without changing reviewed input snapshot",flush=True)
            page.locator("#undo").click();wait_for_revision(page,rev+2)
            assert same_without_rev(state()["project"],p)
            p=state()["project"]
            # The already-reviewed request is stale after generation/undo.
            reject(actual,state(),"stale reviewed source after project mutation")
            probe={}
            for i,c in enumerate(cards):
                f=round((c["start"]+min(1.2,c["duration"]*.65))*FPS)
                probe[f]=preview(page,f)
                probe[f].save(ROOT/f"card-preview-{i:02d}.png")
            chart_start=round(chart["start"]*FPS)
            k=chart_start+min(round(chart["duration"]*FPS)-25,max(30,chart["graphic"]["entry_frames"]+8))
            assert k>chart_start+chart["graphic"]["entry_frames"]
            early=preview(page,chart_start)
            late=preview(page,k);probe[k]=late
            geom=check_chart_geometry(page,chart,k/FPS)
            heights=bar_heights(late,chart,geom)
            assert late.tobytes()!=early.tobytes()
            late.save(ROOT/"comparison-preview.png")
            early.save(ROOT/"comparison-entrance.png")
            page.screenshot(path=str(ROOT/"data-story-editor.png"))
            # Verify browser reload does not change actual native timeline data
            # or the settled chart rendering. No re-generation or manual timeline.
            page.reload();page.wait_for_selector(f'.clip[data-id="{chart["id"]}"]')
            assert state()["project"]==p
            assert page.locator("#localDesign").input_value()=="data_story"
            if not page.locator("#dataStoryDialog").is_visible():page.locator("#dataStoryButton").click()
            assert page.locator("#dataStoryTitle").input_value()==PACK["title"]
            assert not page.locator("#dataStoryReview").is_checked() and page.locator("#dataStoryGenerate").is_disabled()
            assert [float(x) for x in page.locator("#dataStoryRows .data-row-value").evaluate_all("xs=>xs.map(x=>x.value)")]==[r["value"] for r in PACK["rows"]]
            page.locator("#dataStoryClose").click()
            assert preview(page,k).tobytes()==late.tobytes()
            if not NARRATE:
                page.wait_for_function("!document.querySelector('#export').disabled")
                page.locator("#exportQuality").select_option("720p")
                with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=600000) as rendered:
                    page.locator("#export").click()
                assert rendered.value.ok,rendered.value.text()
                report=rendered.value.json()
            else:
                assert initial_narrated_report
                report=initial_narrated_report
            path=DATA/report["url"].lstrip("/")
            n=round(p["duration"]*FPS)
            assert report["frames"]==n and path.exists(),report
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(path)]))["streams"]
            video=next(s for s in info if s["codec_type"]=="video")
            assert (video["width"],video["height"],int(video["nb_frames"]))==(720,1280,n),info
            assert any(s["codec_type"]=="audio" for s in info)==NARRATE,info
            subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(path),"-f","null","-"],check=True)
            raw=subprocess.check_output(["ffmpeg","-v","error","-xerror","-i",str(path),"-an","-vf","scale=90:160:flags=area","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"])
            frames=np.frombuffer(raw,np.uint8).reshape(-1,160,90,3)
            assert len(frames)==n
            metrics=[]
            for idx,image in probe.items():
                expect=np.asarray(image.resize((90,160),Image.Resampling.LANCZOS),dtype=np.int16)
                mae=float(np.mean(abs(frames[idx].astype(np.int16)-expect)))
                assert mae<12,(idx,mae)
                metrics.append({"frame":idx,"preview_decode_mae":mae})
            png=ROOT/"comparison-decoded.png"
            subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(path),"-vf",f"select=eq(n\\,{k})","-frames:v","1","-threads","1","-y",str(png)],check=True)
            with Image.open(png) as im:decoded=bar_heights(im.convert("RGB"),chart,geom,22)
            audio=check_audio(p,scenes,path,report)
            assert report["credits_url"]
            credits=(DATA/report["credits_url"].lstrip("/")).read_text()
            assert PACK["title"] in credits and PACK["metric"] in credits and PACK["unit"] in credits and PACK["as_of"] in credits,credits
            assert "user-supplied" in credits.lower() and ("not independently verified" in credits.lower() or "unverified" in credits.lower()),credits
            for r in PACK["rows"]:
                assert all(t in credits for t in [r["label"],number(r["value"]),r["source_title"]]),credits
                if r.get("source_url"):assert r["source_url"] in credits
            (ROOT/"credits.txt").write_text(credits)
            (ROOT/"project.json").write_text(json.dumps(p,indent=2))
            (ROOT/"export-path.txt").write_text(str(path))
            result={"synthetic_fixture":PACK,"narration":NARRATE,"frames":len(frames),"actual_duration":p["duration"],"preview_decode":metrics,
                "chart_preview_heights":heights,"chart_decoded_heights":decoded,"audio":audio,"quality":report.get("audio_quality"),
                "provider_requests":outside,"backend_proxy_requests":external_backend}
            print("Native Data Story full decode/preview and exact 0-based chart proportions",json.dumps(result),flush=True)
            # One Undo (after removing the optional batch narration revision)
            # restores entire previously reviewed snapshot without touching assets.
            rev=state()["revision"];page.locator("#undo").click();wait_for_revision(page,rev+1)
            if NARRATE:
                assert not track(state()["project"],"Voice"),state()["project"]
                rev=state()["revision"];page.locator("#undo").click();wait_for_revision(page,rev+1)
            assert same_without_rev(state()["project"],before["project"]),("Generation must be one Undo",state()["project"],before["project"])
            rev=state()["revision"];page.locator("#redo").click();wait_for_revision(page,rev+1)
            if NARRATE:
                rev=state()["revision"];page.locator("#redo").click();wait_for_revision(page,rev+1)
            assert same_without_rev(state()["project"],p)
            persisted=state()["project"]
            # Stop browser before server restart: no misleading reconnect errors.
            assert not errors and not outside and not external_backend,(errors,outside,external_backend)
            browser.close();stop();start()
            assert state()["project"]==persisted,"Data Story native persistence lost on restart"
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
            page.goto(BASE);page.wait_for_selector(f'.clip[data-id="{chart["id"]}"]')
            assert state()["project"]==persisted
            page.locator("#autoExport").uncheck()
            page.locator("#provider").select_option("local")
            page.locator("#localDesign").select_option("classic")
            page.locator("#brief").fill("Original abstract test, new ordinary edit.")
            old=state()
            with page.expect_response("**/api/generate") as ordinary:
                page.locator("#run").click()
            assert ordinary.value.ok,ordinary.value.text()
            assert not any(k in ordinary.value.request.post_data_json for k in ("data_story","data_story_confirmed","data_story_revision","data_story_project_id"))
            new,_=wait_job(page,old)
            assert not new["project"].get("data_story"),"Ordinary generation leaked prior reviewed data"
            assert not errors and not outside and not external_backend,(errors,outside,external_backend)
            browser.close()
            result.update({"undo_redo_restart_reset":True,"confirmation_and_backend_validation":True})
            (ROOT/"result.json").write_text(json.dumps(result,indent=2))
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"])
                out.mkdir(parents=True,exist_ok=True)
                import shutil
                for name in ("comparison-preview.png","comparison-decoded.png","data-review.png","data-story-editor.png","credits.txt","project.json","result.json"):
                    shutil.copy2(ROOT/name,out/name)
                for card_preview in ROOT.glob("card-preview-*.png"):
                    shutil.copy2(card_preview,out/card_preview.name)
            print("PASS native actual Data Story UI -> generation -> strict export -> credits -> exact Undo/Redo/restart and ordinary reset",ROOT,flush=True)
    finally:
        stop();log.close();proxy.shutdown();proxy.server_close()

if __name__=="__main__":run()
