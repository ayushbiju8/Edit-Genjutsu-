"""Native Skills library + real browser consent + localhost mock gateway QA.
Mock provider demonstrates exact prompt transport and validated plan application;
it is not evidence of intelligence or real external model instruction adherence.
All skills, reference data, and media are original synthetic test fixtures.
"""
import io, json, os, pathlib, subprocess, tempfile, threading, time, urllib.error, urllib.request, zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import numpy as np
from playwright.sync_api import sync_playwright

REPO=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(REPO/"target/debug/edit-genjutsu"))
PORT=int(os.environ.get("EG_TEST_PORT","17971"));BASE=f"http://127.0.0.1:{PORT}"
ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-native-skills-qa-"))
DATA=ROOT/"data"
FOLDER=ROOT/"selected-style"
FOLDER.mkdir()
ACCENT="#e46ac1"
BRIEF="Make a three-part original geometric story."
REV_BRIEF="Change the selected scene accent to teal."
REV_ACCENT="#23b6cf"
MARK="SELECTED-SKILL-INSTRUCTIONS-SENTINEL"
REF="AUTHORIZED-REFERENCE-TEXT-SENTINEL"
UNSELECTED="UNSELECTED-SKILL-INSTRUCTIONS-MUST-NOT-LEAK"
SCRIPT="PRIVATE-EXECUTABLE-CONTENT-DO-NOT-SEND"
ASSET="UNSUPPORTED-ASSET-CONTENT-DO-NOT-SEND"
KEY="mock-skill-transport-key"
MARKDOWN=f"""---
name: selected-style
description: Synthetic test accent and three scene style.
---
# Original style directions
{MARK}.
Use exactly three scene beats named Arrival, Movement, Rest.
Use accent {ACCENT} and native rings, steps, orbit respectively.
Read the permitted text reference references/creative-notes.md.
"""
OTHER=f"""---
name: unused-style
description: Unrelated synthetic style.
---
{UNSELECTED}
"""
(FOLDER/"SKILL.md").write_text(MARKDOWN)
for dirname,filename,data in [
    ("references","creative-notes.md",f"{REF}\nUse only the native geometric templates."),
    ("scripts","private-test-script.py",f"# {SCRIPT}\nfrom pathlib import Path\nPath({str(ROOT / 'script-executed.flag')!r}).write_text('unexpected')\n"),
    ("assets","private-test-asset.txt",ASSET)]:
    p=FOLDER/dirname;p.mkdir();(p/filename).write_text(data)

OTHER_FOLDER=ROOT/"unused-style";OTHER_FOLDER.mkdir();(OTHER_FOLDER/"SKILL.md").write_text(OTHER)
ZIP=ROOT/"selected-style.zip"
with zipfile.ZipFile(ZIP,"w",zipfile.ZIP_DEFLATED) as z:
    for f in FOLDER.rglob("*"):
        if f.is_file():z.write(f,"selected-style/"+f.relative_to(FOLDER).as_posix())
def zip_bytes(entries):
    out=io.BytesIO()
    with zipfile.ZipFile(out,"w",zipfile.ZIP_DEFLATED) as z:
        for name,data in entries:z.writestr(name,data)
    return out.getvalue()

PLAN={
    "title":"Original Geometry",
    "scenes":[dict(headline=head,detail=detail,creative=dict(theme="paper",layout="editorial",
          accent=ACCENT,visual=visual,motion="drift",weight=1,sticker=""))
          for head,detail,visual in [
            ("Arrival","A ring enters the frame","rings"),
            ("Movement","A geometric series of steps","steps"),
            ("Rest","An orbit slows","orbit")]]
}
BAD={**PLAN,"scenes":[{**PLAN["scenes"][0],"creative":{**PLAN["scenes"][0]["creative"],"accent":"INVALID"}}]+PLAN["scenes"][1:]}
GENERIC={**PLAN,"title":"Generic original plan"}
REQUESTS=[];MODE="selected"
class Gateway(BaseHTTPRequestHandler):
    def do_POST(self):
        payload=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        REQUESTS.append(dict(path=self.path,auth=self.headers.get("Authorization"),payload=payload))
        plan={"edits":[{"op":"set_color","clip":"clip_1","color":REV_ACCENT}]} if MODE=="revision" else (BAD if MODE=="bad" else (GENERIC if MODE=="ordinary" else PLAN))
        body=json.dumps({"choices":[{"message":{"content":json.dumps(plan)}}]}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(body)));self.end_headers();self.wfile.write(body)
    def log_message(self,*args):pass

TOKEN=None
def req(path,data=None,auth=True,context=True):
    headers={}
    if auth and TOKEN:headers["X-EG-Token"]=TOKEN
    if context and TOKEN and path!="/api/state":headers["X-EG-Project"]=state()["project_id"]
    if data is not None:headers["Content-Type"]="application/json"
    with urllib.request.urlopen(urllib.request.Request(BASE+path,None if data is None else json.dumps(data).encode(),headers),timeout=30) as response:
        return json.load(response)
def state():return req("/api/state")
def reject(path,data,statuses,auth=True,context=True):
    try:req(path,data,auth,context)
    except urllib.error.HTTPError as e:
        assert e.code in statuses,(path,e.code,e.read())
        return e.code
    raise AssertionError(("unexpected success",path,data))
def zip_import(blob,authorized="true"):
    boundary="eg-test-boundary-multipart"
    def field(name,val,filename=None):
        disposition=f'Content-Disposition: form-data; name="{name}"'+(f'; filename="{filename}"' if filename else "")
        return b"--"+boundary.encode()+b"\r\n"+disposition.encode()+b"\r\n"+(b"Content-Type: application/zip\r\n" if filename else b"")+b"\r\n"+val+b"\r\n"
    body=field("authorized",authorized.encode())+field("file",blob,"fixture.zip")+b"--"+boundary.encode()+b"--\r\n"
    req=urllib.request.Request(BASE+"/api/skills/import-zip",body,{"Content-Type":"multipart/form-data; boundary="+boundary,"X-EG-Token":TOKEN,"X-EG-Project":state()["project_id"]})
    with urllib.request.urlopen(req,timeout=30) as r:return json.load(r)
def reject_zip(blob,authorized="true"):
    try:zip_import(blob,authorized)
    except urllib.error.HTTPError as e:assert e.code in [400,403,409,413,422],(e.code,e.read());return
    raise AssertionError("malformed or unauthorized ZIP accepted")
def skilllist():return req("/api/skills")["skills"]
def identity(skill):return {k:skill[k] for k in ("id","revision","hash")}
def tracks(p,k):return sorted((c for c in p["clips"] if c["track"]==k),key=lambda c:c["start"])
def wait_gen(page,before,expect_failure=False):
    seq=max([e["seq"] for e in before["events"]] or [0])
    for _ in range(280):
        page.wait_for_timeout(250);s=state()
        events=[e for e in s["events"] if e["seq"]>seq]
        if events and not s["running"]:break
    else:raise AssertionError("generation timeout")
    assert any(e["phase"]=="failed" for e in events)==expect_failure,events
    return s,events
def inspect_prompt(selected,brief=BRIEF):
    captured=REQUESTS[-1]
    assert captured["path"]=="/v1/chat/completions" and captured["auth"]=="Bearer "+KEY
    assert captured["payload"]["model"]=="synthetic-free-mock"
    messages=json.dumps(captured["payload"],ensure_ascii=False)
    assert (MARK in messages)==selected and (REF in messages)==selected,messages
    assert all(x not in messages for x in (UNSELECTED,SCRIPT,ASSET,KEY,str(ROOT),"private-test-script.py","private-test-asset.txt")),messages
    assert brief in messages
def run():
    global TOKEN,MODE
    gateway=ThreadingHTTPServer(("127.0.0.1",0),Gateway)
    threading.Thread(target=gateway.serve_forever,daemon=True).start()
    env=dict(os.environ,EG_PORT=str(PORT),EG_DATA=str(DATA),EG_OPEN_BROWSER="0",
        EG_LLM_URL=f"http://127.0.0.1:{gateway.server_port}/v1",EG_LLM_KEY=KEY,EG_LLM_MODEL="synthetic-free-mock")
    log=(ROOT/"native.log").open("w")
    def start():
        global TOKEN
        TOKEN=None
        process=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
        for _ in range(200):
            try:TOKEN=req("/api/session",context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise AssertionError("native service unavailable")
        return process
    def stop(process):process.terminate();process.wait(timeout=10)
    process=start()
    try:
        initial=state();assert not skilllist()
        # Existing native guards, all unauthorized attempts fail closed.
        reject("/api/skills/import",{"markdown":MARKDOWN,"authorized":True},[403],auth=False)
        reject("/api/skills/import",{"markdown":MARKDOWN,"authorized":True},[400,403,409],context=False)
        reject("/api/skills/import",{"markdown":MARKDOWN},[400,403,422])
        for fixture in [
          {"markdown":"---\nname: ../../escape\ndescription: Invalid\n---\nInvalid"},
          {"markdown":MARKDOWN,"files":[{"path":"../escape.md","text":"x"}]},
          {"markdown":MARKDOWN,"files":[{"path":"/tmp/escape.md","text":"x"}]},
          {"markdown":MARKDOWN,"files":[{"path":"references/duplicate.md","text":"a"},{"path":"references/duplicate.md","text":"b"}]},
          {"markdown":MARKDOWN+"x"*200000}]:
            reject("/api/skills/import",{**fixture,"authorized":True},[400,409,413,422])
        assert not skilllist() and state()["project"]==initial["project"]
        # Real multipart handler, not a browser mock. Bounded ZIP
        # checks reject unauthorized, traversal, duplicate member and
        # ambiguous manifests and compressed over-limit expansion.
        reject_zip(ZIP.read_bytes(),authorized="false")
        for entries in [
          [("SKILL.md",MARKDOWN),("../escape.txt","x")],
          [("SKILL.md",MARKDOWN),("references/duplicate.md","a"),("references/duplicate.md","b")],
          [("SKILL.md",MARKDOWN),("other/SKILL.md",OTHER)],
          [("SKILL.md",MARKDOWN),("assets/large.bin","x"*(21*1024*1024))]]:
            reject_zip(zip_bytes(entries))
        symlink=io.BytesIO()
        with zipfile.ZipFile(symlink,"w") as z:
            z.writestr("SKILL.md",MARKDOWN)
            link=zipfile.ZipInfo("references/link.md");link.create_system=3;link.external_attr=0o120777<<16
            z.writestr(link,"../../outside-secret")
        reject_zip(symlink.getvalue())
        reject_zip(zip_bytes([("SKILL.md",MARKDOWN)]+[(f"assets/tiny-{n}.bin","") for n in range(129)]))
        # EOCD declaration bomb: a tiny original ZIP with forged high entry
        # counts. Native preparse limit must reject before allocation.
        forged=bytearray(ZIP.read_bytes());eocd=forged.rfind(b"PK\x05\x06")
        assert eocd>=0
        forged[eocd+8:eocd+12]=(65534).to_bytes(2,"little")*2
        reject_zip(bytes(forged))
        assert not skilllist() and not (ROOT/"escape.txt").exists()
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-dev-shm-usage","--single-process"]
            opts=dict(headless=True,args=args)
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
            page.goto(BASE);page.locator("#duration").select_option("15");page.locator("#brief").fill(BRIEF)
            page.locator("#skillsButton").click();page.locator("#skillsFolder").set_input_files(str(OTHER_FOLDER))
            assert page.locator("#skillsImport").is_disabled()
            page.locator("#skillsImportConsent").check();page.locator("#skillsImport").click()
            page.wait_for_function("document.querySelectorAll('#skillsSelection input[data-skill-id]').length===1",timeout=30000)
            other=next(s for s in skilllist() if s["name"]=="unused-style")
            page.locator("#skillsZip").set_input_files(str(ZIP))
            assert page.locator("#skillsImport").is_disabled()
            page.locator("#skillsImportConsent").check();page.locator("#skillsImport").click()
            page.wait_for_function("document.querySelectorAll('#skillsSelection input[data-skill-id]').length===2",timeout=30000)
            selected=next(s for s in skilllist() if s["name"]=="selected-style")
            assert len(skilllist())==2
            assert not any(f.name in ("private-test-script.py","private-test-asset.txt") for f in DATA.rglob("*"))
            # No content in list metadata. Detail only returns selected
            # manifest + permitted textual reference; scripts/assets don't execute.
            meta=json.dumps(skilllist());assert all(x not in meta for x in (MARK,REF,UNSELECTED,SCRIPT,ASSET)),meta
            detail=req("/api/skills/detail",{"id":selected["id"]})
            raw=json.dumps(detail);assert MARK in raw and REF in raw and SCRIPT not in raw and ASSET not in raw
            reject("/api/skills/import",{"markdown":MARKDOWN,"authorized":True},[400,409,422])
            assert state()["project"]==initial["project"]
            page.locator(f'[data-review-skill="{selected["id"]}"]').click()
            page.wait_for_function("(m)=>document.querySelector('#skillsPreview').textContent.includes(m)",arg=MARK)
            preview=page.locator("#skillsPreview").text_content()
            assert REF in preview and SCRIPT not in preview and ASSET not in preview and "Inventory only" in preview,preview
            page.screenshot(path=str(ROOT/"skills-dialog-synthetic.png"))
            chosen=page.locator(f'#skillsSelection input[data-skill-id="{selected["id"]}"]')
            chosen.check();page.locator("#skillsClose").click()
            # Unsupported arbitrary interpretation by the local rule planner
            # must be blocked without model traffic or timeline mutation.
            page.locator("#provider").select_option("local")
            prior=state()["project"]
            if page.locator("#run").is_enabled():page.locator("#run").click()
            page.wait_for_timeout(650)
            assert not REQUESTS and state()["project"]==prior
            page.locator("#provider").select_option("freellm")
            consent=page.locator("#skillsShare")
            assert consent.is_visible() and not consent.is_checked()
            if page.locator("#run").is_enabled():page.locator("#run").click()
            page.wait_for_timeout(650)
            assert not REQUESTS and state()["project"]==prior
            consent.check();before=state()
            with page.expect_request("**/api/generate") as captured:page.locator("#run").click()
            request_payload=captured.value.post_data_json
            themed,events=wait_gen(page,before)
            assert len(REQUESTS)==1
            inspect_prompt(True)
            p=themed["project"];assert p["brief"]==BRIEF and p["title"]==PLAN["title"]
            scenes=tracks(p,"Scenes");media=tracks(p,"Media")
            assert [c["text"] for c in scenes]==["Arrival","Movement","Rest"]
            assert [c["style"] for c in media]==["rings","steps","orbit"]
            assert all(c["color"].lower()==ACCENT for c in scenes+media),p["clips"]
            assert all(abs(a["start"]+a["duration"]-b["start"])<1e-6 for a,b in zip(scenes,scenes[1:]))
            assert scenes[0]["start"]==0 and abs(scenes[-1]["start"]+scenes[-1]["duration"]-p["duration"])<1e-6
            assert not any(x in json.dumps([p,events]) for x in (MARK,REF,UNSELECTED,SCRIPT,ASSET,KEY,str(ROOT)))
            assert not consent.is_checked(), "consent must not survive one attempt"
            print("native selected skill prompt/consent and exact three-scene plan PASS",flush=True)
            page.wait_for_function("!document.querySelector('#run').disabled")
            page.wait_for_function("!document.querySelector('#toast').classList.contains('open')")
            page.wait_for_timeout(250)
            page.screenshot(path=str(ROOT/"skills-generated-synthetic.png"))
            # Native actual UI render/encoder (not synthetic manually posted frames).
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=600000)
            mp4=DATA/page.locator("#resultLink").get_attribute("href").lstrip("/")
            subprocess.run(["ffmpeg","-v","error","-i",str(mp4),"-f","null","-"],check=True)
            probe=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json",str(mp4)]))["streams"][0]
            assert (probe["width"],probe["height"],int(probe["nb_frames"]))==(720,1280,round(p["duration"]*p["fps"])),probe
            video=subprocess.check_output(["ffmpeg","-v","error","-i",str(mp4),"-an","-vf","scale=90:160:flags=area","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"])
            frames=np.frombuffer(video,np.uint8).reshape(-1,160,90,3);assert len(frames)==round(p["duration"]*p["fps"])
            accent=np.asarray([228,106,193],dtype=np.int16)
            areas=[]
            for c in scenes:
                f=frames[round((c["start"]+c["duration"]*.55)*p["fps"])].astype(np.int16)
                a=float(np.mean(np.max(abs(f-accent),axis=2)<25))
                assert a>.004,(c,a)
                areas.append(a)
            print("decoded video frames",len(frames),"actual accent pixel fractions",areas,flush=True)
            # New Refine job requires fresh consent and transmits exactly the
            # same approved skill snapshot via the actual localhost gateway.
            # Selected-clip scope aliases the chosen scene as clip_1.
            page.locator(f'.clip[data-id="{scenes[0]["id"]}"]').click()
            page.locator("#refine").click();page.locator("#revisionBrief").fill(REV_BRIEF)
            page.locator("#revisionProvider").select_option("freellm")
            page.locator("#revisionSelected").check()
            rc=page.locator("#revisionSkillsShare");assert rc.is_visible() and not rc.is_checked()
            current=state()["project"]
            if page.locator("#revisionApply").is_enabled():page.locator("#revisionApply").click()
            page.wait_for_timeout(500)
            assert len(REQUESTS)==1 and state()["project"]==current
            assert page.locator("#revisionDialog").is_visible()
            MODE="revision";rc.check();before=state()
            with page.expect_request("**/api/revise") as revision_req:page.locator("#revisionApply").click()
            revise_payload=revision_req.value.post_data_json
            assert revise_payload["skill_selections"]==[identity(selected)] and revise_payload["share_skills"] is True
            assert revise_payload["clip_id"]==scenes[0]["id"]
            revised,revision_events=wait_gen(page,before)
            assert len(REQUESTS)==2;inspect_prompt(True,REV_BRIEF)
            prompt=json.dumps(REQUESTS[-1]["payload"])
            assert scenes[0]["id"] not in prompt and "A ring enters the frame" not in prompt
            expected=[{**c,"color":REV_ACCENT} if c["id"]==scenes[0]["id"] else c for c in current["clips"]]
            assert revised["project"]["clips"]==expected
            assert not any(x in json.dumps([revised["project"],revision_events]) for x in (MARK,REF,UNSELECTED,SCRIPT,ASSET,KEY,str(ROOT)))
            assert not rc.is_checked()
            page.locator("#undo").click()
            page.wait_for_function("(r)=>document.querySelector('#revision').textContent.includes('r'+String(r))",arg=revised["revision"]+1)
            assert state()["project"]["clips"]==current["clips"]
            print("native Refine fresh consent, selected-only prompt, actual clip color and exact undo PASS",flush=True)
            # Replay of the same actual payload minus consent and stale
            # snapshot are API-level guard checks, not UI mocking.
            # Concrete request field names supplied by native integration.
            native_guard_checks(request_payload,selected,prior)
            MODE="bad";before=state();consent.check();page.locator("#run").click()
            failed,events=wait_gen(page,before,True)
            assert failed["project"]==before["project"] and len(REQUESTS)==3
            assert not consent.is_checked()
            inspect_prompt(True)
            # Explicit deselect -> ordinary provider has no selected content
            page.locator("#skillsButton").click();chosen.uncheck();page.locator("#skillsClose").click()
            MODE="ordinary";before=state();page.locator("#run").click();ordinary,_=wait_gen(page,before)
            assert len(REQUESTS)==4;inspect_prompt(False)
            assert ordinary["project"]["title"]==GENERIC["title"]
            assert not errors and not outside,(errors,outside)
            (ROOT/"result.json").write_text(json.dumps(dict(frames=len(frames),accent_pixel_fraction=areas,
                 generation_payload=request_payload,revision_payload=revise_payload,project=p,requests=len(REQUESTS)),indent=2))
            browser.close()
        stop(process);process=start()
        persisted=skilllist();assert {s["id"] for s in persisted}=={selected["id"],other["id"]}
        assert req("/api/skills/detail",{"id":selected["id"]})==detail
        replaced=req("/api/skills/import",{"markdown":MARKDOWN+"\nRevised synthetic text.","authorized":True,"replace":identity(selected)})["skill"]
        assert replaced["id"]==selected["id"] and replaced["revision"]>selected["revision"] and replaced["hash"]!=selected["hash"]
        reject("/api/skills/delete",identity(selected),[400,409,422])
        before=state()["project"];count=len(REQUESTS)
        reject("/api/generate",request_payload,[400,409,422])
        assert state()["project"]==before and len(REQUESTS)==count
        req("/api/skills/delete",identity(replaced));assert [x["id"] for x in skilllist()]==[other["id"]]
        reject("/api/skills/detail",{"id":selected["id"]},[400,404,409,422])
        stop(process);process=start();assert [x["id"] for x in skilllist()]==[other["id"]]
        assert not (ROOT/"script-executed.flag").exists()
        print("PASS native skills storage, consent, one mock planner request, render, invalid plan and persistence",ROOT,flush=True)
    finally:stop(process);gateway.shutdown();log.close()
def native_guard_checks(payload,skill,prior):
    current=state()["project"];count=len(REQUESTS)
    assert payload["skill_selections"]==[identity(skill)] and payload["share_skills"] is True,payload
    for altered in [
      {**payload,"share_skills":False},
      {**payload,"provider":"local"},
      {**payload,"provider":"antigravity"},
      {**payload,"skill_selections":[{**identity(skill),"revision":skill["revision"]+1}]},
      {**payload,"skill_selections":[{**identity(skill),"hash":"0"*64}]},
      {**payload,"skill_selections":[identity(skill),identity(skill)]}]:
        reject("/api/generate",altered,[400,409,422])
    assert state()["project"]==current and len(REQUESTS)==count
    print("native guard local/CLI, missing consent, stale hash/revision and duplicate selection PASS",flush=True)
if __name__=="__main__":run()
