"""Original four-row synthetic reviewed Data Story, actual local UI and MP4.
Run with EG_TEST_BINARY and EG_CHROMIUM, no provider or external requests.
"""
import json
import os
import subprocess
import time
import numpy as np
from PIL import Image
from playwright.sync_api import sync_playwright

# Shared actual-native test helpers; use isolated server and no provider auth.
os.environ.setdefault("EG_TEST_PORT","17987")
from data_story_browser import (
    BASE, BIN, DATA, FPS, ROOT, state, wait_job, normalized_pack, preview,
    check_chart_geometry, bar_heights,
)
PACK={
    "title":"Synthetic lab",
    "metric":"Sample throughput",
    "unit":"units / year",
    "as_of":"Synthetic QA",
    "rows":[
        {"label":"North test station","value":1000000000,"source_title":"Fixture A"},
        {"label":"East test station","value":749999999.99,"source_title":"Fixture B"},
        {"label":"South test station","value":499999999.98,"source_title":"Fixture C"},
        {"label":"West test station","value":249999999.97,"source_title":"Fixture D"},
    ],
}
import data_story_browser as shared
shared.PACK=PACK
shared.REQUESTED=45
env=dict(os.environ,EG_DATA=str(DATA),EG_PORT=str(shared.PORT),EG_OPEN_BROWSER="0")
for k in ["EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_PIPER_BIN","EG_PIPER_MODEL","EG_PIPER_CONFIG"]:
    env.pop(k,None)
# Deny every remote HTTP request in the browser, and route backend proxies to
# a closed localhost port. Only loopback app traffic is permitted.
for k in ["HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"]:
    env[k]="http://127.0.0.1:1"
env["NO_PROXY"]=env["no_proxy"]="127.0.0.1,localhost"
log=(ROOT/"native.log").open("w")
app=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
try:
    for _ in range(200):
        try:
            state();break
        except OSError:time.sleep(.1)
    else:raise RuntimeError("Native app unavailable")
    fixture=ROOT/"adaptive-data.json";fixture.write_text(json.dumps(PACK))
    with sync_playwright() as pw:
        opts={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage"]}
        if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
        browser=pw.chromium.launch(**opts)
        page=browser.new_page(viewport={"width":1440,"height":900})
        outside=[];errors=[]
        page.on("pageerror",lambda e:errors.append(str(e)))
        def route(r):
            if r.request.url.startswith(BASE+"/"):r.continue_()
            else:outside.append(r.request.url);r.abort()
        page.route("**/*",route)
        # Record actual Canvas glyph bounds, without changing rendering.
        page.add_init_script("""(()=>{
          window.chartText=[];
          const proto=CanvasRenderingContext2D.prototype, orig=proto.fillText;
          proto.fillText=function(s,x,y,...rest){
            if(window.captureChartText){
              const t=this.getTransform(),m=this.measureText(s);
              window.chartText.push({s:String(s),size:Number(this.font.match(/([0-9.]+)px/)[1])*t.a*1080/this.canvas.width,
                left:(t.e+t.a*(x-m.actualBoundingBoxLeft))*1080/this.canvas.width,
                right:(t.e+t.a*(x+m.actualBoundingBoxRight))*1080/this.canvas.width,
                top:(t.f+t.d*(y-m.actualBoundingBoxAscent))*1920/this.canvas.height,
                bottom:(t.f+t.d*(y+m.actualBoundingBoxDescent))*1920/this.canvas.height,
                rotation:t.b,canvasWidth:this.canvas.width});
            }
            return orig.call(this,s,x,y,...rest);
          };
        })()""")
        page.goto(BASE)
        page.wait_for_function("document.querySelector('#projectPicker').value.length===32")
        page.locator("#provider").select_option("local")
        page.locator("#duration").select_option("45")
        page.locator("#autoExport").uncheck()
        page.locator("#localDesign").select_option("data_story")
        if not page.locator("#dataStoryDialog").is_visible():page.locator("#dataStoryButton").click()
        page.locator("#dataStoryImport").set_input_files(str(fixture))
        page.wait_for_function("document.querySelectorAll('#dataStoryRows .data-story-row').length===4")
        assert page.locator("#dataStoryGenerate").is_disabled()
        page.locator("#dataStoryReview").check()
        before=state()
        with page.expect_response("**/api/generate") as generated:
            page.locator("#dataStoryGenerate").click()
        assert generated.value.ok,generated.value.text()
        assert normalized_pack(generated.value.request.post_data_json["data_story"])==PACK
        p,events=wait_job(page,before)
        p=p["project"]
        assert normalized_pack(p["data_story"])==PACK
        assert not any(c.get("asset_id") for c in p["clips"])
        chart,=[c for c in p["clips"] if c.get("graphic") and c["graphic"]["kind"]=="comparison"]
        assert chart["graphic"]["items"]==[{"label":r["label"],"value":r["value"]} for r in PACK["rows"]]
        page.wait_for_selector(f'.clip[data-id="{chart["id"]}"]')
        k=round((chart["start"]+2)*FPS)
        preview(page,k-15)
        page.evaluate("window.chartText=[];window.captureChartText=true")
        img=preview(page,k)
        calls=page.evaluate("window.captureChartText=false;window.chartText")
        geom=check_chart_geometry(page,chart,k/FPS)
        assert geom["mode"]=="rows" and geom["legible"],geom
        bar_pixels=bar_heights(img,chart,geom)
        expected=["1,000,000,000","749,999,999.99","499,999,999.98","249,999,999.97"]
        tr=geom["tr"];scale=tr["scale"]
        bounds=(tr["x"]-380*scale,tr["y"]-590*scale,tr["x"]+380*scale,tr["y"]+590*scale)
        for s in expected:
            matching=[c for c in calls if c["s"]==s and c["size"]>=28 and abs(c["rotation"])<1e-6]
            assert matching,(s,calls)
            for c in matching:
                assert c["left"]>=bounds[0] and c["right"]<=bounds[2] and c["top"]>=bounds[1] and c["bottom"]<=bounds[3],(s,c,bounds)
        img.save(ROOT/"adaptive-preview.png")
        print("PASS native 4-row reviewed snapshot, exact actual Canvas glyph sizes/bounds and bars",bar_pixels,flush=True)
        page.locator("#exportQuality").select_option("720p")
        page.wait_for_function("!document.querySelector('#export').disabled")
        with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=600000) as finish:
            page.locator("#export").click()
        assert finish.value.ok,finish.value.text()
        report=finish.value.json()
        video=DATA/report["url"].lstrip("/")
        n=round(p["duration"]*FPS)
        assert report["frames"]==n
        info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(video)]))["streams"]
        assert len(info)==1 and info[0]["codec_type"]=="video" and (info[0]["width"],info[0]["height"],int(info[0]["nb_frames"]))==(720,1280,n)
        subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(video),"-f","null","-"],check=True)
        png=ROOT/"adaptive-decoded.png"
        subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(video),"-vf",f"select=eq(n\\,{k})","-frames:v","1","-threads","1","-y",str(png)],check=True)
        with Image.open(png) as decoded:
            pixels=bar_heights(decoded.convert("RGB"),chart,geom,22)
            mae=float(np.abs(np.array(decoded.convert("RGB"),dtype=np.int16)-np.array(img.resize(decoded.size),dtype=np.int16)).mean())
        assert mae<12,mae
        credits=(DATA/report["credits_url"].lstrip("/")).read_text()
        for row in PACK["rows"]:
            assert row["label"] in credits and shared.number(row["value"]) in credits
        assert not errors and not outside,(errors,outside)
        browser.close()
        print("PASS native adaptive chart full decoded MP4",json.dumps({"frames":n,"duration":p["duration"],"preview":bar_pixels,"decoded":pixels,"mae":mae,"evidence":str(ROOT)}),flush=True)
finally:
    app.terminate()
    try:app.wait(timeout=10)
    except subprocess.TimeoutExpired:app.kill();app.wait()
    log.close()
