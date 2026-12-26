"""Browser user-flow test for explicit imported audio roles and waveform lanes.

Run with EG_CHROMIUM=... python tests/audio_browser.py [path/to/binary]
"""
import json, math, os, pathlib, struct, subprocess, sys, tempfile, time, urllib.request, wave
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=pathlib.Path(sys.argv[1]).resolve() if len(sys.argv)>1 else ROOT/"target/debug/edit-genjutsu"
BASE="http://127.0.0.1:17892"
with tempfile.TemporaryDirectory(prefix="eg-audio-browser-") as tmp:
    tmp=pathlib.Path(tmp)
    speech=tmp/"narration.wav"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","flite=text=The quick brown fox jumps over the lazy dog:voice=slt","-ar","16000","-ac","1",str(speech)],check=True)
    tone=tmp/"calibration.wav"
    with wave.open(str(tone),"wb") as f:
        f.setnchannels(1);f.setsampwidth(2);f.setframerate(16000)
        f.writeframes(b"".join(struct.pack("<h",int(9000*math.sin(i*2*math.pi*440/16000)) if i>=16000 else 0) for i in range(48000)))
    app=subprocess.Popen([str(BIN)],env=dict(os.environ,EG_DATA=str(tmp/"data"),EG_PORT="17892"),stdout=subprocess.DEVNULL)
    def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=2))
    try:
        for _ in range(80):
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
            page.locator("#import").set_input_files([str(tone),str(speech)])
            page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===2",timeout=15000)
            page.locator("#audioRolesButton").click()
            page.locator('select[aria-label="Role for narration.wav"]').select_option("narration")
            page.locator('select[aria-label="Role for calibration.wav"]').select_option("music")
            if os.environ.get("EG_TEST_WORD_CAPTIONS")=="1":page.locator("#audioCaptionMode").select_option("word")
            page.locator("#audioRolesDialog button.primary").click()
            page.locator("#duration").evaluate("el=>{const o=new Option('5 sec','5');el.add(o);el.value='5'}")
            page.locator("#run").click()
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=12",timeout=30000)
            snap=state();p=snap["project"]
            assert {c["track"] for c in p["clips"] if c["track"] in ["Voice","Music"]}=={"Voice","Music"}
            if os.environ.get("EG_TEST_WORD_CAPTIONS")=="1":
                captions=[c for c in p["clips"] if c["track"]=="Captions"]
                assert len(captions)>=5 and any("fox" in c["text"].lower() for c in captions),captions
                assert any("word-timed caption group" in e["message"] for e in snap["events"])
                print("PASS genuine caption mode selected through UI:",[c["text"] for c in captions])
            page.wait_for_function("document.querySelectorAll('.clip.has-waveform .audio-wave path').length===2",timeout=15000)
            assert not errors,errors
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True)
                page.screenshot(path=str(out/"audio-waveforms.png"))
            print("PASS: explicit role dialog -> generated Voice/Music clips -> visible decoded waveform SVG")
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10)
