"""Real inspector-to-preview-to-AAC fade envelope regression.

An original isolated calibration sine is a technical signal, not music.
Run EG_CHROMIUM=... python tests/audio_fades_browser.py [path/to/binary].
"""
import array,json,math,os,pathlib,subprocess,sys,tempfile,time,urllib.request
from playwright.sync_api import sync_playwright
ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=pathlib.Path(sys.argv[1]).resolve() if len(sys.argv)>1 else ROOT/"target/debug/edit-genjutsu"
PORT=os.environ.get("EG_AUDIO_FADE_PORT","17893");BASE="http://127.0.0.1:"+PORT
def samples(path):
    return array.array("h",subprocess.check_output(["ffmpeg","-v","error","-i",str(path),"-vn","-ac","1","-ar","16000","-f","s16le","pipe:1"]))
def rms(samples,t0,t1):
    a=samples[round(t0*16000):round(t1*16000)]
    return math.sqrt(sum(x*x for x in a)/len(a))
with tempfile.TemporaryDirectory(prefix="eg-audio-fades-") as tmp:
    tmp=pathlib.Path(tmp);tone=tmp/"calibration.wav"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","sine=frequency=440:duration=5","-ac","1","-ar","16000",str(tone)],check=True)
    app=subprocess.Popen([str(BIN)],env=dict(os.environ,EG_DATA=str(tmp/"data"),EG_PORT=PORT),stdout=subprocess.DEVNULL)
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
            # Observe real HTMLAudio volume assignments without replacing playback.
            page.add_init_script("window.__egAudio=[];const OriginalAudio=window.Audio;window.Audio=function(...args){const a=new OriginalAudio(...args);window.__egAudio.push(a);return a}")
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.locator("#import").set_input_files(str(tone))
            page.wait_for_function("document.querySelectorAll('#assetGrid .asset-card').length===1",timeout=15000)
            page.locator("#duration").evaluate("el=>{el.add(new Option('5 sec','5'));el.value='5'}")
            page.locator("#run").click()
            page.wait_for_function("!document.querySelector('#run').disabled && document.querySelectorAll('.clip').length>=12",timeout=30000)
            clip=next(c for c in state()["project"]["clips"] if c["track"]=="Voice")
            page.locator(f'.clip[data-id="{clip["id"]}"]').click()
            page.locator("#clipFadeIn").fill("1");page.locator("#clipFadeOut").fill("1.5");page.locator("#clipVolume").fill("0.65")
            page.locator("#apply").click()
            page.wait_for_timeout(500)
            saved=next(c for c in state()["project"]["clips"] if c["id"]==clip["id"])
            assert (saved["fade_in"],saved["fade_out"],saved["volume"])==(1.,1.5,.65),saved
            def scrub(t):
                page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",t)
            def preview_gain(t,threshold):
                scrub(t);page.locator("#play").click()
                page.wait_for_function("t=>Number(document.querySelector('#scrub').value)>t && window.__egAudio.length>0",arg=t+.1,timeout=5000)
                v,ts=page.evaluate("()=>[window.__egAudio.at(-1).volume,Number(document.querySelector('#scrub').value)]")
                page.locator("#play").click()
                expected=.65*min(1,ts)*min(1,(5-ts)/1.5)
                assert abs(v-expected)<threshold,(v,ts,expected)
                return v,ts
            intro=preview_gain(.35,.065);mid=preview_gain(2.0,.065);outro=preview_gain(4.15,.065)
            assert intro[0] < mid[0] and outro[0] < mid[0]
            page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
            page.wait_for_function("!document.querySelector('#resultLink').hidden || document.querySelector('#exportProgress').textContent.toLowerCase().includes('fail')",timeout=180000)
            url=page.locator("#resultLink").get_attribute("href");assert url and url.endswith(".mp4")
            rendered=tmp/"data"/url.lstrip("/")
            if not rendered.exists():
                # Project-aware versions may store in nested project dirs.
                matches=list((tmp/"data").rglob(pathlib.Path(url).name));assert len(matches)==1,matches;rendered=matches[0]
            original=samples(tone);output=samples(rendered)
            ref=rms(original,1.5,2.0)
            early=rms(output,.15,.25)/ref;middle=rms(output,1.5,2.0)/ref;late=rms(output,4.65,4.85)/ref
            assert .55<middle<.75 and early<middle*.35 and late<middle*.3,(early,middle,late)
            assert not errors,errors
            if os.environ.get("EG_TEST_OUTPUT"):
                out=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);out.mkdir(parents=True,exist_ok=True);page.screenshot(path=str(out/"audio-fades.png"))
            print("PASS real fade inspector, preview gain samples",intro,mid,outro,"decoded AAC RMS ratios",round(early,3),round(middle,3),round(late,3),flush=True)
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10)
