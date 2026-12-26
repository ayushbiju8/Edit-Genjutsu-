"""Audio role and caption-mode drafts persist across reload for each project."""
import json,os,pathlib,subprocess,tempfile,time,urllib.request
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=os.environ.get("EG_AUDIO_DRAFT_PORT","17897")
BASE="http://127.0.0.1:"+PORT
with tempfile.TemporaryDirectory(prefix="eg-audio-draft-") as tmp:
    tmp=pathlib.Path(tmp);tone=tmp/"calibration.wav"
    # Isolated technical signal, not music.
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","sine=frequency=440:duration=2",str(tone)],check=True)
    binary=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
    env=dict(os.environ,EG_DATA=str(tmp/"data"),EG_PORT=PORT)
    app=subprocess.Popen([binary],env=env,stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=2))
    try:
        for _ in range(100):
            try:state();break
            except OSError:time.sleep(.1)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opts={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_function("document.querySelector('#projectPicker').value.length===32")
            first=state()["project_id"]
            def import_tone():
                page.locator("#import").set_input_files(str(tone))
                page.wait_for_function("!document.querySelector('#audioRolesButton').hidden",timeout=15000)
                p=state()["project"];assert len(p["assets"])==1
                return p["assets"][0]["id"]
            def open_dialog():
                page.locator("#audioRolesButton").click()
                return page.locator('select[aria-label="Role for calibration.wav"]'),page.locator("#audioCaptionMode")
            def expect_draft(role,timing):
                a,b=open_dialog()
                assert a.input_value()==role,(role,a.input_value())
                assert b.input_value()==timing,(timing,b.input_value())
                page.locator("#audioRolesDialog button.primary").click()
            def reload():
                expected=state()["project_id"]
                page.reload();page.wait_for_function("(id)=>document.querySelector('#projectPicker').value===id",arg=expected)
                page.wait_for_function("!document.querySelector('#audioRolesButton').hidden")
            a_first=import_tone()
            a,b=open_dialog();assert a.input_value()=="narration" and b.input_value()=="segment"
            a.select_option("music");b.select_option("word")
            page.locator("#audioRolesDialog button.primary").click();reload();expect_draft("music","word")
            # Same filename, distinct asset/project IDs: no draft bleed.
            page.locator("#newProject").click();page.locator("#newProjectName").fill("Other audio draft")
            page.locator("#projectDialog button[value=create]").click()
            page.wait_for_function("document.querySelector('#projectTitle').textContent==='Other audio draft' && !document.querySelector('#projectDialog').open")
            second=state()["project_id"];assert second!=first
            page.wait_for_function("document.querySelector('#audioRolesButton').hidden")
            a_second=import_tone();assert a_second!=a_first
            expect_draft("narration","segment")
            a,b=open_dialog();a.select_option("sfx");page.locator("#audioRolesDialog button.primary").click()
            reload();expect_draft("sfx","segment")
            def switch(id):
                page.locator("#projectPicker").select_option(id)
                page.wait_for_function("(id)=>document.querySelector('#projectPicker').value===id && !document.querySelector('#audioRolesButton').hidden && !document.querySelector('#newProject').disabled",arg=id)
                assert state()["project_id"]==id
            switch(first);expect_draft("music","word")
            switch(second);expect_draft("sfx","segment")
            # Undo import removes the associated draft entry; restoring the
            # asset should default from actual project state, not stale choice.
            page.locator("#undo").click()
            page.wait_for_function("document.querySelector('#audioRolesButton').hidden && !document.querySelector('#redo').disabled")
            stored=page.evaluate("(id)=>JSON.parse(localStorage.getItem('eg.audio-draft.v1:'+id))",second)
            assert a_second not in stored["roles"],stored
            page.locator("#redo").click()
            page.wait_for_function("!document.querySelector('#audioRolesButton').hidden && !document.querySelector('#undo').disabled")
            expect_draft("narration","segment")
            # Verify the stored draft uses only local IDs/enums, no filename.
            first_saved=page.evaluate("(id)=>JSON.parse(localStorage.getItem('eg.audio-draft.v1:'+id))",first)
            assert first_saved=={"roles":{a_first:"music"},"captionMode":"word"},first_saved
            assert not errors,errors
            browser.close()
            print("PASS: pre-Generate audio roles/caption mode survive reload, independent project choices, stale asset draft pruning, no media names stored")
    finally:
        app.terminate();app.wait(timeout=10)
