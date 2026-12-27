"""Native acceptance for Data Story's reviewed local row illustrations.
Original synthetic PNGs/data, actual UI generation and strict MP4, no network.
EG_TEST_BINARY and EG_CHROMIUM required; EG_TEST_OUTPUT optional.
"""
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import threading
import time
import numpy as np
from PIL import Image, ImageDraw
from playwright.sync_api import sync_playwright
os.environ.setdefault("EG_TEST_PORT","17983")
import data_story_browser as h
from data_story_browser import ROOT,DATA,BIN,BASE,PORT,FPS,PACK,req,state,wait_job,preview,payload,reject,normalized_pack,track,same_without_rev,wait_for_revision,expected_cards

NAMES=["private-fixture-landscape.png","private-fixture-portrait.png","private-fixture-unrelated.png"]
COLORS=[(241,12,161),(33,205,2),(255,140,15)]
CORNERS=[(245,20,30),(25,241,240),(185,17,242),(252,234,19)]
SIZES=[(400,190),(190,400),(400,400)]
def fixtures():
    files=[]
    for size,name,color in zip(SIZES,NAMES,COLORS):
        im=Image.new("RGB",size,color);d=ImageDraw.Draw(im)
        w,b=size;cw,ch=round(w*.18),round(b*.18)
        for rect,c in zip([(0,0,cw,ch),(w-cw,0,w-1,ch),(0,b-ch,cw,b-1),(w-cw,b-ch,w-1,b-1)],CORNERS):
            d.rectangle(rect,fill=c)
        path=ROOT/name;im.save(path);files.append(path)
    return files
def mask(a,color,tol):
    return np.max(np.abs(a-np.array(color,dtype=np.int16)),axis=2)<=tol
def photo_check(img,row,c,tol=11):
    ar=np.asarray(img.convert("RGB"),dtype=np.int16)
    if not c:
        for color in COLORS:assert mask(ar,color,tol).sum()<30,("unexpected fixture",color)
        return {"image":False}
    inset=c["effects"]["inset"];own=mask(ar,COLORS[row],tol)
    assert own.sum()>1000,(row,"missing original photo")
    for other in range(3):
        if other!=row:assert mask(ar,COLORS[other],tol).sum()<30,("wrong photo",row,other)
    w,b=img.size;x0=round(w*inset["x"]);x1=round(w*(inset["x"]+inset["width"]));y0=round(b*inset["y"]);y1=round(b*(inset["y"]+inset["height"]))
    yy,xx=np.where(own);assert xx.min()>=x0-3 and xx.max()<=x1+3 and yy.min()>=y0-3 and yy.max()<=y1+3
    cx=(x0+x1)/2;cy=(y0+y1)/2
    for i,color in enumerate(CORNERS):
        qy,qx=np.where(mask(ar,color,tol));assert qy.size>60,("corner lost/cropped",row,i,qy.size)
        assert qx.min()>=x0-4 and qx.max()<=x1+4 and qy.min()>=y0-4 and qy.max()<=y1+4,("landmark outside aperture",row,i)
        assert (qx.mean()<cx)==(i%2==0) and (qy.mean()<cy)==(i<2),("landmark geometry",row,i)
    return {"image":True,"row":row,"bounds":[int(xx.min()),int(yy.min()),int(xx.max()),int(yy.max())],"aperture":[x0,y0,x1,y1]}
def guards(s,m):
    p=payload(s,data_story_images=m,data_story_images_confirmed=True)
    tests=[
        ("missing permission",{k:v for k,v in p.items() if k!="data_story_images_confirmed"}),
        ("false permission",{**p,"data_story_images_confirmed":False}),
        ("empty permission",{**p,"data_story_images":[]}),
        ("duplicate row",{**p,"data_story_images":[m[0],{**m[1],"row_index":0}]}),
        ("duplicate image",{**p,"data_story_images":[m[0],{**m[1],"asset_id":m[0]["asset_id"]}]}),
        ("remote URL",{**p,"data_story_images":[{"row_index":0,"asset_id":"https://example.org/a.png"}]}),
        ("unknown ID",{**p,"data_story_images":[{"row_index":0,"asset_id":"f"*32}]}),
        ("unknown field",{**p,"data_story_images":[{**m[0],"url":"https://example.org/a.png"}]}),
        ("invalid row",{**p,"data_story_images":[{**m[0],"row_index":3}]}),
        ("stale revision",{**p,"data_story_revision":s["revision"]-1}),
        ("wrong mode",{**p,"local_design":"classic"})]
    for why,x in tests:reject(x,s,why)
    print("PASS native image mapping permission, duplicates, missing/remote, revision and mode guards",flush=True)
def project_check(p,before,m):
    assert normalized_pack(p["data_story"])==PACK and p["data_story_images"]==m
    assert p["assets"]==before["assets"]
    scenes=track(p,"Scenes");assert len(scenes)==5
    frame=0
    for scene in scenes:
        assert round(scene["start"]*FPS)==frame;frame+=round(scene["duration"]*FPS)
    assert frame==round(p["duration"]*FPS)
    media=[c for c in track(p,"Media") if c["asset_id"]];assert len(media)==2
    for mapping in m:
        c=next(c for c in media if c["asset_id"]==mapping["asset_id"]);row=scenes[mapping["row_index"]+1]
        assert c["start"]==row["start"] and c["duration"]==row["duration"]
        assert c["effects"]["fit"]=="contain" and not c["effects"]["frame"] and c["effects"]["inset"]
        assert all(.96<=k["value"]<=1 for k in c["keyframes"])
        assert len([g for g in track(p,"Graphics") if g["text"]=="USER-SELECTED ILLUSTRATION" and g["start"]==row["start"]])==1
        card=[g for g in track(p,"Graphics") if g["style"]=="fact_card" and g["start"]==row["start"]]
        assert len(card)==1 and card[0]["scale"]==1 and card[0]["y"]==0
    cards=[c for c in track(p,"Graphics") if c["style"]=="fact_card"]
    assert {c["text"] for c in cards[1:]}==expected_cards()
    chart,=[c for c in track(p,"Graphics") if c.get("graphic") and c["graphic"]["kind"]=="comparison"]
    assert chart["graphic"]["items"]==[{"label":r["label"],"value":r["value"]} for r in PACK["rows"]]
    return scenes,media,chart
def run():
    env=dict(os.environ,EG_DATA=str(DATA),EG_PORT=str(PORT),EG_OPEN_BROWSER="0")
    for k in ["EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_PIPER_BIN","EG_PIPER_MODEL","EG_PIPER_CONFIG"]:env.pop(k,None)
    proxy=http.server.ThreadingHTTPServer(("127.0.0.1",0),h.RejectProxy)
    threading.Thread(target=proxy.serve_forever,daemon=True).start()
    for key in ["HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"]:env[key]=f"http://127.0.0.1:{proxy.server_port}"
    env["NO_PROXY"]=env["no_proxy"]="127.0.0.1,localhost"
    log=(ROOT/"native.log").open("w");app=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
    try:
        for _ in range(200):
            try:h.TOKEN=req("/api/session",include_context=False)["token"];break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("Native app unavailable")
        fixture=ROOT/"reviewed-data.json";fixture.write_text(json.dumps(PACK))
        files=fixtures()
        with sync_playwright() as pw:
            opts={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage","--disable-setuid-sandbox"]}
            if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
            errors=[];outside=[]
            page.on("pageerror",lambda e:errors.append(str(e)))
            def route(r):
                if r.request.url.startswith(BASE+"/"):r.continue_()
                else:outside.append(r.request.url);r.abort()
            page.route("**/*",route)
            page.add_init_script("""(()=>{window.renderedText=[];
              const p=CanvasRenderingContext2D.prototype,o=p.fillText;
              p.fillText=function(s,x,y,...rest){
               if(window.captureText){const m=this.measureText(s),t=this.getTransform(),ch=this.canvas.height;
                window.renderedText.push({s:String(s),top:(t.f+t.d*(y-m.actualBoundingBoxAscent))*1920/ch,
                bottom:(t.f+t.d*(y+m.actualBoundingBoxDescent))*1920/ch});}
               return o.call(this,s,x,y,...rest);
              };
            })()""")
            page.goto(BASE);page.wait_for_function("document.querySelector('#projectPicker').value.length===32")
            for i,path in enumerate(files,1):
                page.locator("#import").set_input_files(str(path))
                page.wait_for_function("(n)=>document.querySelectorAll('.asset-card img').length===n",arg=i)
            s=state();ids=[next(a["id"] for a in s["project"]["assets"] if a["name"]==name) for name in NAMES]
            mappings=[{"row_index":0,"asset_id":ids[0]},{"row_index":1,"asset_id":ids[1]}];guards(s,mappings)
            page.locator("#provider").select_option("local");page.locator("#duration").select_option("45")
            page.locator("#autoExport").uncheck();page.locator("#localDesign").select_option("data_story")
            if not page.locator("#dataStoryDialog").is_visible():page.locator("#dataStoryButton").click()
            page.locator("#dataStoryImport").set_input_files(str(fixture))
            page.wait_for_function("document.querySelectorAll('.data-story-image-row select').length===3")
            selects=page.locator(".data-story-image-row select");approval=page.locator(".data-story-image-widget input[type=checkbox]")
            page.locator("#dataStoryReview").check()
            selects.nth(0).select_option(ids[0]);selects.nth(1).select_option(ids[1])
            assert [selects.nth(i).input_value() for i in range(3)]==[ids[0],ids[1],""]
            assert selects.nth(1).locator(f'option[value="{ids[0]}"]').evaluate("e=>e.disabled")
            assert not approval.is_checked() and page.locator("#dataStoryGenerate").is_disabled()
            assert not page.locator("#dataStoryReview").is_checked()
            page.locator("#dataStoryReview").check();approval.check();assert page.locator("#dataStoryGenerate").is_enabled()
            value=page.locator("#dataStoryRows .data-row-value").nth(0);value.fill("25.50")
            assert not approval.is_checked() and page.locator("#dataStoryGenerate").is_disabled()
            value.fill("25.25");page.locator("#dataStoryReview").check()
            selects.nth(0).select_option(ids[0]);selects.nth(1).select_option(ids[1]);page.locator("#dataStoryReview").check();approval.check()
            assert page.locator("#dataStoryGenerate").is_enabled();page.screenshot(path=str(ROOT/"reviewed-mappings.png"))
            before=state()
            with page.expect_response("**/api/generate") as response:page.locator("#dataStoryGenerate").click()
            assert response.value.ok,response.value.text()
            actual=response.value.request.post_data_json
            assert actual["data_story_images"]==mappings and actual["data_story_images_confirmed"] is True
            generated,_=wait_job(page,before);p=generated["project"];assert p["revision"]==before["revision"]+1
            scenes,media,chart=project_check(p,before["project"],mappings)
            reject(actual,state(),"stale mapping after generation")
            page.wait_for_selector(f'.clip[data-id="{chart["id"]}"]')
            probes={}
            for i,scene in enumerate(scenes):
                start=round(scene["start"]*FPS);n=round(scene["duration"]*FPS)
                c=next((x for x in media if x["start"]==scene["start"]),None)
                for frame in ([start+2,start+n//2,start+n-2] if c else [start+n//2]):
                    if c and frame==start+n//2:page.evaluate("window.renderedText=[];window.captureText=true")
                    image=preview(page,frame);photo_check(image,i-1,c)
                    if c and frame==start+n//2:
                        calls=page.evaluate("window.captureText=false;window.renderedText")
                        labels=[l for l in calls if l["s"]=="USER-SELECTED ILLUSTRATION"];assert labels
                        aperture=c["effects"]["inset"];a0=aperture["y"]*1920;a1=(aperture["y"]+aperture["height"])*1920
                        assert all(l["bottom"]<a0 or l["top"]>a1 for l in labels)
                        assert PACK["rows"][i-1]["source_title"] in " ".join(l["s"] for l in calls)
                    probes[frame]=(i-1,c,image);image.save(ROOT/f"preview-{frame:04}.png")
            print("PASS actual import, image selection and review invalidation, exact generation, sampled corner/disclosure previews; exporting",flush=True)
            page.locator("#exportQuality").select_option("720p");page.wait_for_function("!document.querySelector('#export').disabled")
            with page.expect_response(lambda r:"/api/export/" in r.url and "/finish" in r.url,timeout=600000) as finish:page.locator("#export").click()
            assert finish.value.ok,finish.value.text();report=finish.value.json();video=DATA/report["url"].lstrip("/")
            n=round(p["duration"]*FPS);assert report["frames"]==n
            info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(video)]))["streams"]
            assert len(info)==1 and (info[0]["codec_type"],info[0]["width"],info[0]["height"],int(info[0]["nb_frames"]))==("video",720,1280,n)
            # Decode every source frame; downscale only for association mask.
            proc=subprocess.Popen(["ffmpeg","-v","error","-xerror","-i",str(video),"-f","rawvideo","-pix_fmt","rgb24","-vf","scale=180:320","pipe:1"],stdout=subprocess.PIPE)
            try:
                for frame in range(n):
                    b=proc.stdout.read(180*320*3);assert len(b)==180*320*3,(frame,len(b))
                    a=np.frombuffer(b,dtype=np.uint8).reshape((320,180,3)).astype(np.int16)
                    active=next((i for i,scene in enumerate(scenes) if round(scene["start"]*FPS)<=frame<round((scene["start"]+scene["duration"])*FPS)),None);assert active is not None
                    for i,color in enumerate(COLORS):
                        pixels=int(mask(a,color,30).sum())
                        assert (pixels>1000 if active==i+1 and i<2 else pixels<30),(frame,active,i,pixels)
                assert not proc.stdout.read(1);assert proc.wait()==0
            finally:
                if proc.poll() is None:proc.kill();proc.wait()
            metrics=[]
            for frame,(i,c,img) in sorted(probes.items()):
                png=ROOT/f"decoded-{frame:04}.png"
                subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(video),"-vf",f"select=eq(n\\,{frame})","-frames:v","1","-threads","1","-y",str(png)],check=True)
                decoded=Image.open(png).convert("RGB");geometry=photo_check(decoded,i,c,35)
                mae=float(np.abs(np.asarray(decoded,dtype=np.int16)-np.asarray(img.resize(decoded.size),dtype=np.int16)).mean())
                assert mae<10,(frame,mae);metrics.append({"frame":frame,"mae":mae,**geometry})
            credits=(DATA/report["credits_url"].lstrip("/")).read_text()
            assert "NOT FACTUAL PROOF" in credits and "Bench A: user-selected illustration" in credits and "Bench B: user-selected illustration" in credits
            assert "Bench C: user-selected illustration" not in credits
            for name,id in zip(NAMES,ids):assert name not in credits and id not in credits
            for row in PACK["rows"]:assert row["label"] in credits and row["source_title"] in credits
            assert not errors and not outside and not h.external_backend,(errors,outside,h.external_backend)
            rev=state()["revision"];page.locator("#undo").click();wait_for_revision(page,rev+1)
            assert same_without_rev(state()["project"],before["project"])
            rev=state()["revision"];page.locator("#redo").click();wait_for_revision(page,rev+1)
            assert same_without_rev(state()["project"],p)
            reset=state();req("/api/edit",{"revision":reset["revision"],"command":{"op":"reset","title":"Reset","brief":"","duration":30}})
            wait_for_revision(page,reset["revision"]+1);assert not state()["project"].get("data_story") and not state()["project"].get("data_story_images")
            assert state()["project"]["assets"]==p["assets"]
            (ROOT/"project.json").write_text(json.dumps(p,indent=2));(ROOT/"credits.txt").write_text(credits)
            result={"frames":n,"duration":p["duration"],"decoded_all_frame_association_checks":n,"sampled_preview_export":metrics,"remote_requests":outside,"backend_proxy_requests":h.external_backend,"undo_redo_reset":True}
            (ROOT/"result.json").write_text(json.dumps(result,indent=2));shutil.copyfile(video,ROOT/"associated-images.mp4");browser.close()
            if os.environ.get("EG_TEST_OUTPUT"):
                dest=pathlib.Path(os.environ["EG_TEST_OUTPUT"]);dest.mkdir(parents=True,exist_ok=True)
                for f in ROOT.iterdir():
                    if f.is_file():shutil.copyfile(f,dest/f.name)
            print("PASS native UI, full decoded frame checks, aperture/corners, preview/export parity, credits/undo/redo/reset",json.dumps(result),str(ROOT),flush=True)
    finally:
        app.terminate()
        try:app.wait(timeout=10)
        except subprocess.TimeoutExpired:app.kill();app.wait()
        log.close();proxy.shutdown();proxy.server_close()
if __name__=="__main__":run()
