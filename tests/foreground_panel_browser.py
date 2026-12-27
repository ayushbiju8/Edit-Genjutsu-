"""Original synthetic panel geometry, same actual video-frame matte and native export.
A deliberately authored QA fixture, not evidence of autonomous creative selection.
No external media, network, credentials, soundtrack or paid model.
"""
import base64, bisect, io, json, os, pathlib, re, subprocess, tempfile, time
from PIL import Image
from playwright.sync_api import sync_playwright
import reference_edit_browser as qa

ROOT=pathlib.Path(__file__).resolve().parents[1]
BIN=os.environ.get("EG_TEST_BINARY",str(ROOT/"target/debug/edit-genjutsu"))
qa.PORT=int(os.environ.get("EG_TEST_PORT","17921"));qa.BASE=f"http://127.0.0.1:{qa.PORT}"
with tempfile.TemporaryDirectory(prefix="eg-foreground-panel-") as d:
    root=pathlib.Path(d);data=root/"data";(data/"media").mkdir(parents=True);(data/"projects").mkdir()
    aid="a"*32;pid="1"*32;raw=data/"media"/f"{aid}.webm"
    subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","color=c=red:s=640x360:r=30:d=1","-f","lavfi","-i","color=c=blue:s=640x360:r=30:d=1","-filter_complex","[0:v]drawbox=x=265:y=115:w=110:h=130:color=lime:t=fill[a];[1:v]drawbox=x=265:y=115:w=110:h=130:color=yellow:t=fill[b];[a][b]concat=n=2:v=1:a=0[v]","-map","[v]","-c:v","libvpx","-crf","8","-b:v","0","-pix_fmt","yuv420p","-an",str(raw)],check=True)
    asset={"id":aid,"name":"Original synthetic panel fixture","kind":"video","url":f"/media/{aid}.webm","duration":2.}
    scenes=[{"id":"b"*32,"track":"Scenes","start":0.,"duration":1.,"presentation":"clean","motion":"none"},{"id":"c"*32,"track":"Scenes","start":1.,"duration":1.,"presentation":"clean","motion":"none"}]
    media=[{"id":ident*32,"track":"Media","start":float(k),"duration":1.,"source_in":float(k),"asset_id":aid,"style":"media","motion":"none","effects":{"fit":"cover","frame":False,"ambient":False,"foreground_panel":panel,"crop_focus_x":.5,"crop_focus_y":.5}} for k,(ident,panel) in enumerate([("d","four_five"),("e","square")])]
    project=dict(revision=0,title="Original synthetic foreground panel",duration=2.,fps=30,width=1080,height=1920,brief="QA only",assets=[asset],clips=scenes+media)
    (data/"projects"/f"{pid}.json").write_text(json.dumps(dict(label="Panel geometry",project=project,history=[],redo=[])))
    (data/"active.json").write_text(json.dumps(dict(id=pid)))
    env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(qa.PORT),EG_OPEN_BROWSER="0")
    for k in ("EG_LLM_KEY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY"):env.pop(k,None)
    app=subprocess.Popen([BIN],env=env,stdout=subprocess.DEVNULL)
    try:
      for _ in range(120):
        try:qa.TOKEN=qa.req("/api/session",context=False)["token"];break
        except OSError:time.sleep(.1)
      else:raise AssertionError("server not available")
      with sync_playwright() as pw:
        args=["--no-sandbox","--disable-dev-shm-usage","--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1"]
        browser=pw.chromium.launch(headless=True,executable_path=os.environ["EG_CHROMIUM"],args=args)
        page=browser.new_page(viewport={"width":1440,"height":900});errors=[];acks=[];native=[]
        page.on("pageerror",lambda e:errors.append(str(e)))
        page.route(re.compile(r'^(?!http://127\.0\.0\.1:'+str(qa.PORT)+r'/|blob:|data:)'),lambda r:r.abort())
        def response(r):
          m=re.search(r'/frame/(\d+)$',r.url)
          if m and r.ok:acks.append(int(m.group(1)))
          if r.url.endswith("/original-frame"):native.append((r.status,r.headers.get("x-eg-source-index"),r.headers.get("x-eg-source-pts")))
        page.on("response",response);page.goto(qa.BASE)
        page.wait_for_function("!document.querySelector('#export').disabled")
        assert qa.state()["project"]["clips"][-1]["effects"]["foreground_panel"]=="square"
        def image_at(t):
          page.locator("#scrub").evaluate("(el,t)=>{el.value=t;el.dispatchEvent(new Event('input'))}",t)
          page.wait_for_timeout(700)
          return Image.open(io.BytesIO(base64.b64decode(page.locator("#canvas").evaluate("el=>el.toDataURL('image/png')").split(",")[1]))).convert("RGB")
        def sample(im,x,y):return im.getpixel((round(im.width*x),round(im.height*y)))
        def verify(im,which):
          outside=sample(im,.10,.10);inside=sample(im,.10,.25);edge=sample(im,.1,.18);middle=sample(im,.5,.5)
          if which==0:
            assert inside[0]>180 and inside[1]<70 and outside[0]<inside[0]-50,(outside,inside)
            assert edge[0]>180 and middle[1]>180,(edge,middle)
          else:
            assert inside[2]>180 and inside[0]<70 and outside[2]<inside[2]-50,(outside,inside)
            assert edge[2]<inside[2]-50 and middle[0]>170 and middle[1]>170,(edge,middle)
          return [outside,inside,edge,middle]
        preview0=verify(image_at(.25),0);preview1=verify(image_at(1.25),1)
        assert verify(image_at(.25),0)==preview0
        page.locator("#originalDecoder").select_option("native");page.locator("#exportQuality").select_option("720p")
        old=page.locator("#resultLink").get_attribute("href") or "";page.locator("#export").click();terminal=qa.wait_strict_terminal(page,old,timeout=240000)
        assert terminal["ok"] and acks==list(range(60)) and len(native)==60,(terminal,len(acks),len(native))
        pts=[float(x["best_effort_timestamp_time"]) for x in json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_frames","-show_entries","frame=best_effort_timestamp_time","-of","json",str(raw)]))["frames"]]
        for k,(status,index,stamp) in enumerate(native):
          i=bisect.bisect_right(pts,k/30+.00125)-1;assert status==200 and int(index)==i and abs(float(stamp)-pts[i])<1e-7
        movie=data/terminal["href"].lstrip("/")
        for frame,which,preview in [(8,0,preview0),(38,1,preview1)]:
          png=subprocess.check_output(["ffmpeg","-v","error","-i",str(movie),"-vf",f"select=eq(n\\,{frame})","-frames:v","1","-threads","1","-c:v","png","-f","image2pipe","-"])
          pixels=verify(Image.open(io.BytesIO(png)).convert("RGB"),which)
          assert max(abs(a-b) for x,y in zip(pixels,preview) for a,b in zip(x,y))<20,(pixels,preview)
        assert not errors,errors
        browser.close()
        print("PASS synthetic native panel geometry, same-frame dim matte, reverse seek, preview/export pixels, exact 60 source PTS; non-autonomous QA only")
    finally:app.terminate();app.wait(timeout=10)
