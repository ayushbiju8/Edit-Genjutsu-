"""Real backend worker commits drive target-aware, animated presence overlays.

Run with EG_BINARY=/path/to/edit-genjutsu (or target/debug/edit-genjutsu).
Uses local planner only, no provider keys, no export/media required. Optional
EG_TEST_OUTPUT directory receives a screenshot of real concurrent cursors.
"""
import io, json, os, pathlib, statistics, subprocess, tempfile, time, urllib.request
from playwright.sync_api import sync_playwright

ROOT=pathlib.Path(__file__).resolve().parents[1]
PORT=int(os.environ.get("EG_TEST_PORT","17889"))
BASE=f"http://127.0.0.1:{PORT}"
binary=pathlib.Path(os.environ.get("EG_BINARY",str(ROOT/"target/debug/edit-genjutsu")))
with tempfile.TemporaryDirectory(prefix="eg-presence-") as tmp:
    app=subprocess.Popen([str(binary)],env=dict(os.environ,EG_DATA=str(pathlib.Path(tmp)/"data"),EG_PORT=str(PORT)),stdout=subprocess.DEVNULL)
    try:
        for _ in range(100):
            try: urllib.request.urlopen(BASE+"/api/session",timeout=1).close();break
            except OSError:time.sleep(.1)
        with sync_playwright() as pw:
            args=["--no-sandbox","--disable-setuid-sandbox","--disable-dev-shm-usage"]
            if os.environ.get("EG_TEST_SINGLE_PROCESS"):args.append("--single-process")
            opt={"headless":True,"args":args}
            if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
            browser=pw.chromium.launch(**opt)
            page=browser.new_page(viewport={"width":1440,"height":900},reduced_motion="no-preference")
            errors=[];page.on("pageerror",lambda e:errors.append(str(e)))
            page.goto(BASE);page.wait_for_selector("#assetGrid .asset-card")
            page.evaluate("""() => {
              window.presenceSamples=[];window.presenceTransitions=[];
              document.querySelector('#timelineCursors').addEventListener('transitionrun',e=>{
                const el=e.target;if(e.propertyName==='transform'&&el.classList.contains('agent-cursor'))window.presenceTransitions.push({seq:Number(el.dataset.seq),worker:el.dataset.worker,target:el.dataset.target});
              });
              window.presenceRecorder=setInterval(()=>{
                const panel=document.querySelector('#timelineCursors').getBoundingClientRect();
                const timeline=[...document.querySelectorAll('#timelineCursors .agent-cursor[data-visible="true"]')].map(e=>{
                  const item=[...document.querySelectorAll('#tracks .clip')].find(c=>c.dataset.id===e.dataset.target);
                  if(!item)return null;
                  const r=item.getBoundingClientRect();
                  const tr=new DOMMatrix(getComputedStyle(e).transform);
                  const {worker,target,seq,x,y}=e.dataset;
                  return {worker,target,seq:Number(seq),x:Number(x),y:Number(y),cx:tr.m41,cy:tr.m42,
                    inside:Number(x)+panel.left>=r.left-.5&&Number(x)+panel.left<=r.right+.5&&Number(y)+panel.top>=r.top-.5&&Number(y)+panel.top<=r.bottom+.5};
                }).filter(Boolean);
                const preview=[...document.querySelectorAll('#cursorLayer .agent-cursor[data-visible="true"]')].map(e=>({worker:e.dataset.worker,target:e.dataset.target,seq:Number(e.dataset.seq)}));
                if(timeline.length||preview.length)window.presenceSamples.push({t:Number(document.querySelector('#scrub').value),timeline,preview,painted:[...document.querySelectorAll('#timelineCursors .agent-cursor[data-visible="true"]')].filter(e=>Number(getComputedStyle(e).opacity)>.65).length});
              },32);
            }""")
            page.locator("#duration").select_option("15")
            page.locator("#brief").fill("Motion and clarity. Thoughtful visual focus. Clear intentional animation. A useful ending."+(" Details build meaning. Find the rhythm. Keep the story moving. Leave a lasting impression." if os.environ.get("EG_CAPTURE_GIF") else ""))
            page.locator("#run").click()
            page.wait_for_function("""() => [...document.querySelectorAll('#timelineCursors .agent-cursor[data-visible="true"]')].filter(e=>Number(getComputedStyle(e).opacity)>.7).length>=2 && [...document.querySelectorAll('#cursorLayer .agent-cursor[data-visible="true"]')].some(e=>Number(getComputedStyle(e).opacity)>.65)""",timeout=30000)
            out=os.environ.get("EG_TEST_OUTPUT")
            if out:
                pathlib.Path(out).mkdir(parents=True,exist_ok=True)
                page.screenshot(path=str(pathlib.Path(out)/"live_presence.png"))
                if os.environ.get("EG_CAPTURE_GIF"):
                    from PIL import Image
                    frames=[];ticks=[]
                    deadline=time.monotonic()+8
                    while time.monotonic()<deadline:
                        ticks.append(time.monotonic())
                        im=Image.open(io.BytesIO(page.screenshot(type="jpeg",quality=82))).convert("RGB")
                        im.thumbnail((960,600),Image.Resampling.LANCZOS);frames.append(im)
                        if len(frames)>=2 and not page.locator("#run").is_disabled():break
                        page.wait_for_timeout(65)
                    if len(frames)>=2:
                        gaps=[max(20,round((b-a)*1000)) for a,b in zip(ticks,ticks[1:])]
                        frames[0].save(pathlib.Path(out)/"live_presence.gif",save_all=True,append_images=frames[1:],duration=gaps+[round(statistics.median(gaps))],loop=0)
                        print(f"Captured {len(frames)} actual browser screenshots across {ticks[-1]-ticks[0]:.2f}s (no interpolated frames)",flush=True)
            page.wait_for_function("!document.querySelector('#run').disabled",timeout=30000)
            snapshot=json.load(urllib.request.urlopen(BASE+"/api/state"))
            events={e["seq"]:e for e in snapshot["events"] if e["phase"]=="committed" and e.get("target")}
            clips={c["id"]:c for c in snapshot["project"]["clips"]}
            page.wait_for_timeout(550)
            samples=page.evaluate("window.presenceSamples")
            assert samples,"no live cursor samples"
            assert max(len(s["timeline"]) for s in samples)>=2,"workers never concurrently visible"
            assert max(s["painted"] for s in samples)>=2,"concurrent cursor elements were not visually painted"
            assert any(s["preview"] for s in samples),"no composition pointer observed on a rendered target"
            seen=set();moved=False;previous={}
            for sample in samples:
                for c in sample["timeline"]:
                    ev=events[c["seq"]]
                    assert (ev["worker"],ev["target"])==(c["worker"],c["target"]),(ev,c)
                    assert c["inside"],("cursor destination outside actual clip",c)
                    prev=previous.get(c["worker"])
                    if prev and prev["target"]!=c["target"] and abs(c["cx"]-c["x"])+abs(c["cy"]-c["y"])>2:moved=True
                    previous[c["worker"]]=c
                    seen.add(c["seq"])
                for c in sample["preview"]:
                    ev=events[c["seq"]]
                    assert (ev["worker"],ev["target"])==(c["worker"],c["target"])
                    clip=clips[c["target"]];t=sample["t"]
                    assert clip["track"] in ["Scenes","Media","Graphics","Captions"]
                    assert clip["start"]-1e-6<=t<clip["start"]+clip["duration"]+1e-6,("off-scene cursor",clip,t)
            transitions=page.evaluate("window.presenceTransitions")
            for c in transitions:
                ev=events[c["seq"]]
                assert (ev["worker"],ev["target"])==(c["worker"],c["target"])
            assert moved or transitions,"no compositor transition between genuine committed targets"
            assert len(seen)>=5,seen
            # A manual seek during the recent-edits window disengages auto-follow;
            # the preview never retains pointers whose actual clip is elsewhere.
            page.locator("#scrub").evaluate("el=>{el.value=.5;el.dispatchEvent(new Event('input'))}")
            assert page.locator("#followWorkers").get_attribute("aria-pressed")=="false"
            page.wait_for_timeout(300)
            for id in page.locator('#cursorLayer .agent-cursor[data-visible="true"]').evaluate_all("xs=>xs.map(x=>x.dataset.target)"):
                c=clips[id];assert c["start"]<=.5<c["start"]+c["duration"]
            # Reloading reconstructs the timeline and log, but does not animate history.
            page.reload();page.wait_for_selector(".clip")
            page.wait_for_timeout(500)
            assert page.locator('.agent-cursor[data-visible="true"]').count()==0
            assert not errors,errors
            print(f"PASS: {len(seen)} genuine commit targets, concurrent workers, in-flight cursor interpolation, target bounds, off-scene suppression, manual hold, no historical replay, no JS errors")
            browser.close()
    finally:
        app.terminate();app.wait(timeout=10)
