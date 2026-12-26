"""Offline synthetic source montage QA: real native generation, preview and MP4.

Only the browser's search/import HTTP responses are mocked to select from
locally staged, original synthetic test images with synthetic provenance.
This is NOT a Commons download or rights validation test; sources_smoke.py
covers native import security guards. All actual timeline planning,
rendering, encoding, credit generation and state persistence are native.
"""
import json, os, pathlib, subprocess, tempfile, time, urllib.request
import numpy as np
from PIL import Image
from playwright.sync_api import sync_playwright

REPO = pathlib.Path(__file__).resolve().parents[1]
BIN = os.environ.get("EG_TEST_BINARY", str(REPO / "target/debug/edit-genjutsu"))
PORT = int(os.environ.get("EG_TEST_PORT", "17963"))
BASE = f"http://127.0.0.1:{PORT}"
ROOT = pathlib.Path(tempfile.mkdtemp(prefix="eg-sourced-photo-qa-"))
DATA = ROOT / "data"
DATA.mkdir()
MEDIA = DATA / "media"
MEDIA.mkdir()
TOPIC = "Synthetic botanical studies"
COLORS = [(178,62,66),(59,164,77),(55,94,182),(174,135,44),(100,80,160)]
ASSETS = []
for n, rgb in enumerate(COLORS):
    w,h=720,1280
    yy,xx=np.mgrid[:h,:w];u=xx/w;v=yy/h
    # Main central texture extends well beyond the intended text margins.
    shade=19*np.sin(2*np.pi*(u*9+v*3))+13*np.cos(2*np.pi*v*12)
    im=np.clip(np.asarray(rgb)[None,None,:]+shade[:,:,None],0,255).astype(np.uint8)
    for j in range(4):
        disk=(u-(.22+.17*j))**2+((v-(.30+.12*(j%2)))*h/w)**2<.048**2
        im[disk]=tuple(min(255,c+40) for c in rgb)
    name=f"prior-local.png" if n==4 else f"study-{n}.png"
    Image.fromarray(im).save(MEDIA/name)
    asset=dict(id=f"asset-{n}",name=name,kind="image",url=f"/media/{name}",duration=0.)
    if n<4:
        asset["source"]=dict(source_id=f"commons:synthetic-{n}",title=f"Original synthetic study {n}",
           author=f"Synthetic test author {n}",page=f"https://commons.wikimedia.org/wiki/File:EG_test_fixture_{n}.png",
           license="CC0",license_url="https://creativecommons.org/publicdomain/zero/1.0/")
    ASSETS.append(asset)
# Optional stock regression input: original generated silent MP4, same
# synthetic provenance convention; never downloaded or asserted as Pexels.
stock_path=MEDIA/"synthetic-stock.mp4"
subprocess.run(["ffmpeg","-v","error","-f","lavfi","-i","testsrc2=s=180x320:r=30","-t","5","-c:v","libx264","-threads","1","-pix_fmt","yuv420p",str(stock_path)],check=True)
stock=dict(id="stock-local-fixture",name=stock_path.name,kind="video",url="/media/"+stock_path.name,duration=5.,source=dict(
    source_id="pexels:synthetic-test",title="Original synthetic moving stock",author="Synthetic stock fixture",
    page="https://www.pexels.com/video/eg-synthetic-fixture/",license="Pexels",license_url="https://www.pexels.com/license/"))
ASSETS.append(stock)
(DATA/"project.json").write_text(json.dumps(dict(revision=0,title="Test",duration=5.,fps=30,
        width=1080,height=1920,brief="",clips=[],assets=ASSETS)))
CANDIDATES=[dict(id=f"candidate-{i}",source=a["source"],width=720,height=1280,bytes=(DATA/a["url"].lstrip("/")).stat().st_size) for i,a in enumerate(ASSETS[:4])]
RECOMMENDED=[2,0,3]
def state():return json.load(urllib.request.urlopen(BASE+"/api/state",timeout=5))
def generate_api(payload):
    token=json.load(urllib.request.urlopen(BASE+"/api/session"))["token"]
    pid=state()["project_id"]
    req=urllib.request.Request(BASE+"/api/generate",json.dumps(payload).encode(),{"Content-Type":"application/json","X-EG-Token":token,"X-EG-Project":pid})
    with urllib.request.urlopen(req,timeout=60) as r:return json.load(r)
def ff(*args):return subprocess.check_output(["ffmpeg","-v","error",*map(str,args)])
def tr(p,k):return sorted([c for c in p["clips"] if c["track"]==k],key=lambda c:c["start"])
def wait_done(page,rev):
    for _ in range(240):
        page.wait_for_timeout(250)
        s=state()
        if s["revision"]!=rev and not s["running"]:break
    else:raise AssertionError(s)
    page.wait_for_function("!document.querySelector('#run').disabled",timeout=60000)
    assert not any(x["phase"]=="failed" for x in s["events"]),s["events"]
    return s
def frames(path):
    shape=(160,90)
    raw=ff("-i",path,"-an","-vf","scale=90:160:flags=area","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1")
    return np.frombuffer(raw,np.uint8).reshape(-1,*shape,3)
def main():
    env=dict(os.environ,EG_DATA=str(DATA),EG_PORT=str(PORT),EG_OPEN_BROWSER="0")
    for key in ("EG_PEXELS_KEY","EG_LLM_KEY","EG_OPENVERSE_ID","EG_OPENVERSE_SECRET"):env.pop(key,None)
    with (ROOT/"native.log").open("w") as log:
        proc=subprocess.Popen([BIN],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            for _ in range(300):
                try:initial=state();break
                except OSError:time.sleep(.1)
            else:raise AssertionError("native server unavailable")
            assert [a["id"] for a in initial["project"]["assets"]]==[a["id"] for a in ASSETS]
            with sync_playwright() as pw:
                opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
                if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
                browser=pw.chromium.launch(**opts); page=browser.new_page(viewport={"width":1440,"height":900})
                errors=[];outside=[];transport={};recommendation={"recommended_ids":[CANDIDATES[i]["id"] for i in RECOMMENDED]}
                page.on("pageerror",lambda e:errors.append(str(e)))
                page.on("request",lambda r:outside.append(r.url) if r.url.startswith(("http:","https:")) and not r.url.startswith(BASE+"/") else None)
                def search(route):
                    transport["search"]=route.request.post_data_json
                    route.fulfill(json=dict(search_id="synthetic-test-search",discovery="offline synthetic fixture",
                            candidates=CANDIDATES,**recommendation))
                def imported(route):
                    transport["import"]=route.request.post_data_json
                    ids=transport["import"]["ids"]
                    selected=[ASSETS[next(i for i,c in enumerate(CANDIDATES) if c["id"]==cid)] for cid in ids]
                    route.fulfill(json=dict(assets=selected,revision=state()["revision"]))
                page.route("**/api/sources/search",search)
                page.route("**/api/sources/import",imported)
                page.goto(BASE);page.locator("#duration").select_option("15")
                page.locator("#findWebMedia").click();page.locator("#sourceTopic").fill(TOPIC)
                # Recommendation metadata is never an authority to select
                # unknown IDs, and a missing list must not mean first three.
                recommendation.clear()
                page.locator("#sourceSearch").click()
                page.wait_for_function("document.querySelectorAll('#sourceResults input').length===4 && !document.querySelector('#sourceSearch').disabled")
                assert page.locator("#sourceResults input:checked").count()==0
                assert page.locator("#sourceImport").is_disabled()
                recommendation["recommended_ids"]=[CANDIDATES[3]["id"],"unknown",CANDIDATES[3]["id"],CANDIDATES[1]["id"]]
                page.locator("#sourceSearch").click()
                page.wait_for_function("!document.querySelector('#sourceSearch').disabled")
                checked=page.locator("#sourceResults input:checked").evaluate_all("xs=>xs.map(x=>x.value)")
                assert set(checked)=={CANDIDATES[3]["id"],CANDIDATES[1]["id"]},checked
                recommendation["recommended_ids"]=[CANDIDATES[i]["id"] for i in RECOMMENDED]
                with page.expect_request("**/api/generate",timeout=60000) as request:
                    page.locator("#sourceAuto").click()
                gen=request.value.post_data_json
                assert transport["search"]==dict(query=TOPIC,project_id=initial["project_id"],revision=initial["revision"]),transport
                assert transport["import"]["search_id"]=="synthetic-test-search"
                assert transport["import"]["ids"]==[CANDIDATES[i]["id"] for i in RECOMMENDED],transport
                ids={ASSETS[i]["id"] for i in RECOMMENDED}
                assert set(gen["visual_asset_ids"])==ids and gen["brief"]==TOPIC and gen["provider"]=="local",gen
                scoped=wait_done(page,initial["revision"]);p=scoped["project"]
                (ROOT/"project.json").write_text(json.dumps(p,indent=2))
                media=tr(p,"Media");scenes=tr(p,"Scenes")
                assert len(media)>=len(ids) and set(c["asset_id"] for c in media)==ids,media
                assert all(a["asset_id"]!=b["asset_id"] for a,b in zip(media,media[1:])),media
                assert scenes and scenes[0]["start"]==0 and abs(scenes[-1]["start"]+scenes[-1]["duration"]-p["duration"])<1e-6
                assert all(abs(a["start"]+a["duration"]-b["start"])<1e-6 for a,b in zip(scenes,scenes[1:])),scenes
                # Free of template filler and narration/invented facts. Only
                # wording from brief/actual synthetic source labels or blank
                # visual-only beats; avoid guessing specific title design.
                text=[c["text"] for c in p["clips"] if c["track"] in ("Scenes","Graphics","Captions") and c["text"]]
                banned=("every great idea","break the pattern","thought that stays","did you know","change the world")
                assert all(not any(b in t.lower() for b in banned) for t in text),text
                assert p["title"]==TOPIC and all(t==TOPIC for t in text),text
                graphics=tr(p,"Graphics");assert len(graphics)==1 and graphics[0]["text"]==TOPIC and graphics[0]["start"]==0 and graphics[0]["duration"]<=2.6,graphics
                assert not tr(p,"Voice") and not tr(p,"Captions"),p["clips"]
                assert all(any(k["property"]=="scale" for k in c["keyframes"]) for c in media),media
                print("scoped media:",[(c["asset_id"],c["start"],c["duration"],c["motion"]) for c in media],"text:",text,flush=True)
                # Native default matte is editable per image; changing the
                # checkbox must be reversible without changing the timeline.
                assert all(c["effects"].get("ambient") and c["effects"]["fit"]=="contain" for c in media),media
                first=media[0]
                page.locator(f'.clip[data-id="{first["id"]}"]').click()
                if not page.locator("#effectAmbient").is_visible():
                    page.locator("#mediaEffects summary").click()
                checkbox=page.locator("#effectAmbient")
                assert checkbox.is_visible() and checkbox.is_enabled() and checkbox.is_checked()
                rev=state()["revision"]
                checkbox.uncheck();page.locator("#apply").click()
                changed=wait_done(page,rev)["project"]
                assert not next(c for c in changed["clips"] if c["id"]==first["id"])["effects"].get("ambient",False)
                assert all(c["effects"].get("ambient") for c in tr(changed,"Media") if c["id"]!=first["id"])
                rev=state()["revision"];page.locator("#undo").click()
                restored=wait_done(page,rev)["project"]
                assert restored["clips"]==p["clips"],restored
                print("default ambient checkbox toggle and exact undo PASS",flush=True)
                page.locator("#exportQuality").select_option("720p");page.locator("#export").click()
                page.wait_for_function("!document.querySelector('#resultLink').hidden",timeout=600000)
                mp4=DATA/page.locator("#resultLink").get_attribute("href").lstrip("/")
                ff("-i",mp4,"-f","null","-")
                probe=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(mp4)]))
                v=next(s for s in probe["streams"] if s["codec_type"]=="video")
                assert (v["width"],v["height"],int(v["nb_frames"]))==(720,1280,round(p["duration"]*p["fps"])),probe
                f=frames(mp4);assert len(f)==round(p["duration"]*p["fps"])
                # Match actual decoded central hue to each expected source,
                # plus central texture motion between interior sample frames.
                # Title and border decorations cannot alone satisfy this check.
                metrics=[]
                center=lambda k:f[k,40:87,20:70].astype(np.float32)
                target=np.asarray(COLORS,np.float32);target/=np.sum(target,axis=1,keepdims=True)
                for c in media:
                    a=round((c["start"]+c["duration"]*.28)*p["fps"])
                    b=round((c["start"]+c["duration"]*.72)*p["fps"])
                    expected=int(c["asset_id"].split("-")[-1])
                    z=center(a);q=center(b)
                    mean=np.median(z,axis=(0,1));chrom=mean/(np.sum(mean)+1e-6)
                    observed=int(np.argmin(np.linalg.norm(target-chrom,axis=1)))
                    diff=float(np.mean(abs(z-q)));texture=float(np.std(z.mean(-1)))
                    assert observed==expected,(c,observed,mean)
                    assert diff>1.0 and texture>4,(c,diff,texture)
                    metrics.append(dict(asset=c["asset_id"],diagnostic_frames=[a,b],hue_match=observed,texture_motion_mae=diff,texture_std=texture))
                href=page.locator("#sourceExportLink").get_attribute("href")
                assert href and not page.locator("#sourceExportLink").is_hidden()
                credits=urllib.request.urlopen(BASE+href).read().decode()
                for a in ASSETS[:4]:
                    src=a["source"]
                    if a["id"] in ids:
                        assert all(src[k] in credits for k in ("title","author","page","license_url")),credits
                    else:assert src["title"] not in credits and src["author"] not in credits
                assert ASSETS[4]["name"] not in credits
                (ROOT/"credits.txt").write_text(credits)
                (ROOT/"results.json").write_text(json.dumps(dict(transport=transport,generation=gen,frames=len(f),metrics=metrics,text=text),indent=2))
                print("native decoded montage:",metrics,flush=True)
                # Native ordinary local planning remains available after
                # scoped edit; the request has no visual_asset_ids property.
                page.locator("#brief").fill("Every great idea begins with a question. Keep motion meaningful.")
                rev=state()["revision"]
                with page.expect_request("**/api/generate") as ordinary:
                    page.locator("#run").click()
                assert not ordinary.value.post_data_json.get("visual_asset_ids"),ordinary.value.post_data_json
                q=wait_done(page,rev)["project"];assert tr(q,"Scenes") and q["brief"].startswith("Every great idea")
                # Mixed image + licensed stock remains on the normal local plan,
                # not a special photograph-only montage. No live stock API.
                rev=state()["revision"]
                generate_api(dict(brief="Original first beat. Second beat. Final beat.",duration=5,provider="local",
                                  visual_asset_ids=[stock["id"],ASSETS[0]["id"]]))
                mixed=wait_done(page,rev)["project"]
                assert tr(mixed,"Media") and {c["asset_id"] for c in tr(mixed,"Media")} <= {stock["id"],ASSETS[0]["id"]}
                assert len(tr(mixed,"Scenes"))==3 and all(c.get("presentation","legacy")=="legacy" for c in tr(mixed,"Scenes")),mixed
                assert not errors and not outside,(errors,outside)
                browser.close()
            print("PASS native scoped photo montage and ordinary generation",ROOT,flush=True)
        finally:
            proc.terminate();proc.wait(timeout=10)
if __name__=="__main__":main()
