"""Actual strict same-raw decoder lane A/B, original long-GOP moving fixtures.
No production instrumentation, no provider/cloud, no altered timeline between
binaries. Run serially after render host is quiet:
  python tests/reference_decoder_lanes_ab_browser.py BASELINE CANDIDATE --trials 3 --cancel
EG_CHROMIUM may name the installed Chromium. A/B speed is reported, not presumed.
"""
import argparse,hashlib,http.server,json,os,pathlib,shutil,statistics,subprocess,tempfile,threading,time
import numpy as np
import psutil
from playwright.sync_api import sync_playwright
import reference_edit_browser as fixture
import reference_mixed_native_browser as mixed

ROOT=pathlib.Path(tempfile.mkdtemp(prefix="eg-strict-decoder-ab-"))
FPS=fixture.FPS
PORT=int(os.environ.get("EG_TEST_PORT","17971"))
RAW=ROOT/"raw-long-gop.mp4";REF=ROOT/"mixed-reference.mp4"

# Test-only instrumentation. Mark only video elements CREATED while the
# export is active; warm preview elements predate tracing. Read real setters
# and actual presentation callbacks, no fabricated timing/frames.
TRACE_SCRIPT="""(()=>{
 const ids=new WeakMap();let seq=0;
 const state={active:false,events:[]};
 window.__decoderTrace=state;
 window.__beginDecoderTrace=()=>{state.events=[];state.active=true;seq=0;};
 window.__endDecoderTrace=()=>{state.active=false;return state.events.slice()};
 const frame=()=>{const v=document.querySelector('#exportProgress')?.textContent||'';const m=v.match(/^(\\d+) \\/ /);return m?Number(m[1]):0};
 const create=Document.prototype.createElement;
 Document.prototype.createElement=function(name,...args){
  const el=create.call(this,name,...args);
  if(state.active&&String(name).toLowerCase()==='video'){const id=++seq;ids.set(el,id);state.events.push({kind:'create',id,frame:frame()})}
  return el;
 };
 const timed=Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype,'currentTime');
 Object.defineProperty(HTMLMediaElement.prototype,'currentTime',{...timed,set:function(t){
  const id=ids.get(this);
  if(state.active&&id)state.events.push({kind:'seek',id,frame:frame(),from:timed.get.call(this),to:t,source:this.src,wall:performance.now()});
  return timed.set.call(this,t);
 }});
 const rvfc=HTMLVideoElement.prototype.requestVideoFrameCallback;
 HTMLVideoElement.prototype.requestVideoFrameCallback=function(cb){
  const id=ids.get(this);
  if(!state.active||!id)return rvfc.call(this,cb);
  return rvfc.call(this,(n,m)=>{
    if(state.active)state.events.push({kind:'presented',id,frame:frame(),pts:m.mediaTime,wall:performance.now()});
    cb(n,m);
  });
 };
 const rm=Element.prototype.removeAttribute;
 Element.prototype.removeAttribute=function(name){
  const id=ids.get(this);
  if(state.active&&id&&String(name).toLowerCase()==='src')state.events.push({kind:'release',id,frame:frame()});
  return rm.call(this,name);
 };
})()"""

def create_originals():
    source=ROOT/"raw-calibration-base.mp4"
    fixture.make_video(source,fixture.RAWSEC,False)
    # Explicit 150-frame GOP with B frames; input is original synthetic
    # moving/barcode+chirp media, no third-party material or copied music.
    subprocess.run(["ffmpeg","-v","error","-i",str(source),"-c:v","libx264","-crf","16","-g","150","-keyint_min","150","-sc_threshold","0","-bf","2","-threads","1","-pix_fmt","yuv420p","-c:a","copy","-y",str(RAW)],check=True)
    source.unlink();mixed.make_reference(REF,True,1140)
    pts=json.loads(subprocess.check_output(["ffprobe","-v","error","-select_streams","v:0","-show_entries","frame=key_frame,best_effort_timestamp_time","-of","json",str(RAW)]))["frames"]
    keys=[i for i,x in enumerate(pts) if x["key_frame"]==1]
    assert len(pts)==FPS*fixture.RAWSEC and max(b-a for a,b in zip(keys,keys[1:]))>=120,keys
    manifest={str(p):hashlib.sha256(p.read_bytes()).hexdigest() for p in [RAW,REF]}
    (ROOT/"fixture-manifest.json").write_text(json.dumps({"sha256":manifest,"keyframes":keys},indent=2))
    return manifest

class Reject(http.server.BaseHTTPRequestHandler):
    blocked=[]
    def deny(self):
        self.blocked.append(self.command);self.send_response(403);self.end_headers()
    do_CONNECT=do_GET=do_POST=do_PUT=do_HEAD=do_PATCH=do_DELETE=deny
    def log_message(self,*args):pass

def native(binary,data):
    proxy=http.server.ThreadingHTTPServer(("127.0.0.1",0),Reject)
    threading.Thread(target=proxy.serve_forever,daemon=True).start();Reject.blocked.clear()
    env=dict(os.environ,EG_DATA=str(data),EG_PORT=str(PORT),EG_OPEN_BROWSER="0")
    for k in list(env):
        if k.startswith("EG_ACTION_") or k in {"EG_LLM_KEY","EG_ALLOW_AGY","EG_PEXELS_KEY","EG_ELEVENLABS_KEY","EG_ELEVENLABS_API_KEY","EG_ALLOW_MCP"}:env.pop(k,None)
    for k in ["HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"]:env[k]=f"http://127.0.0.1:{proxy.server_port}"
    env["NO_PROXY"]=env["no_proxy"]="127.0.0.1,localhost"
    fixture.DATA=data;fixture.PORT=PORT;fixture.BASE=f"http://127.0.0.1:{PORT}"
    log=(data.parent/(data.name+"-native.log")).open("w")
    app=subprocess.Popen([binary],env=env,stdout=log,stderr=subprocess.STDOUT)
    for _ in range(150):
        try:fixture.TOKEN=fixture.req("/api/session",context=False)["token"];return app,proxy,log
        except OSError:time.sleep(.1)
    app.terminate();app.wait(10);proxy.shutdown();proxy.server_close();log.close();raise RuntimeError("native app unavailable")
def stop(native_handle):
    app,proxy,log=native_handle;app.terminate();app.wait(10);proxy.shutdown();proxy.server_close();log.close()

def browser_page(pw,trace=False):
    opts=dict(headless=True,args=["--no-sandbox","--disable-dev-shm-usage","--single-process"])
    if os.environ.get("EG_CHROMIUM"):opts["executable_path"]=os.environ["EG_CHROMIUM"]
    browser=pw.chromium.launch(**opts);page=browser.new_page(viewport={"width":1440,"height":900})
    outside=[];errors=[]
    page.on("pageerror",lambda e:errors.append(str(e)))
    def route(r):
        if r.request.url.startswith(fixture.BASE+"/"):r.continue_()
        else:outside.append(r.request.url);r.abort()
    page.route("**/*",route)
    if trace:page.add_init_script(TRACE_SCRIPT)
    page.goto(fixture.BASE)
    return browser,page,outside,errors

def prepare(binary):
    data=ROOT/"reviewed-project";handle=native(binary,data)
    try:
        with sync_playwright() as pw:
            browser,page,outside,errors=browser_page(pw)
            page.locator("#import").set_input_files([str(RAW),str(REF)])
            for _ in range(200):
                page.wait_for_timeout(200);s=fixture.state()
                if len(s["project"]["assets"])==2:break
            else:raise AssertionError("native import timeout")
            assets={a["name"]:a for a in s["project"]["assets"]}
            raw=assets[RAW.name];ref=assets[REF.name]
            page.locator("#duration").select_option("15");page.locator("#brief").fill("Original synthetic reference style")
            page.locator("#localDesign").select_option("reference_edit")
            page.locator("#referenceAsset").select_option(ref["id"]);page.locator("#referenceRaw").select_option(raw["id"])
            page.locator("#referencePreserveAudio").check();page.locator("#referenceAuthorized").check()
            with page.expect_response("**/api/reference/analyze",timeout=120000) as response:page.locator("#referenceAnalyze").click()
            assert response.value.ok,response.value.text();profile=response.value.json()["profile"];mixed.check_profile(profile,True)
            before=fixture.state();page.locator("#run").click();p=fixture.wait_job(page,before)[0]
            metrics=fixture.check_project(p,raw,ref,profile,True);mixed.verify_quota(p,metrics)
            assert sum(h>0 for h in metrics["overlap_frames"])>=2 and min(metrics["genuine_gaps"])>60,metrics
            assert not any(k["property"]=="scale" for c in fixture.tr(p,"Media") for k in c.get("keyframes",[])), "fixture requires neutral camera scale"
            assert not outside and not errors and not Reject.blocked
            browser.close()
            (ROOT/"reviewed-project.json").write_text(json.dumps(p,indent=2))
            print("Prepared exact once-generated reference project",json.dumps(metrics),flush=True)
            return data,p
    finally:stop(handle)

def copy_workspace(source,dest):
    dest.mkdir()
    for name in ["media","projects"]:shutil.copytree(source/name,dest/name)
    shutil.copyfile(source/"active.json",dest/"active.json")

def terminate_state(page,old,timeout=600000):
    r=page.wait_for_function("""old=>{
      const result=document.querySelector('#resultLink'),box=document.querySelector('#exportBox'),
        cancel=document.querySelector('#cancelExport'),progress=document.querySelector('#exportProgress');
      const href=result.getAttribute('href');
      if(!result.hidden&&href&&href!==old)return {ok:true,href};
      if(!box.hidden&&result.hidden&&cancel.disabled&&progress.textContent.trim())return {ok:false,message:progress.textContent};
      return false;
    }""",arg=old,timeout=timeout).json_value()
    return r

def trace_metrics(events,p,lane_count):
    create=[e for e in events if e["kind"]=="create"];release=[e for e in events if e["kind"]=="release"]
    ids={e["id"] for e in create};assert len(create)==len(ids)==lane_count,(create,lane_count)
    assert ids=={e["id"] for e in release},(create,release)
    raw=next(a for a in p["assets"] if a["id"]==p["reference_edit"]["raw_asset_id"])
    seeks=[e for e in events if e["kind"]=="seek"]
    assert seeks and all(e["source"].endswith(raw["url"]) for e in seeks)
    assert all(e["id"] in ids and 0<=e["frame"]<450 for e in seeks)
    media=fixture.tr(p,"Media")
    active=lambda n:[c for c in media if fixture.frame(c["start"])<=n<fixture.frame(c["start"]+c["duration"])]
    overlap={n for n in range(450) if len(active(n))==2}
    overlap_seeks=[e for e in seeks if e["frame"] in overlap]
    distance=lambda values:sum(abs(e["to"]-e["from"]) for e in values)
    # CFR source requests should be distinct in each lane. Repeated A->B->A
    # within one output frame, where B is adjacent, is a retry-shaped cycle.
    # Initial alternate/reconfirmation attempts are included in excess seeks,
    # not asserted to be exact retries (browser exposes no retry branch hook).
    buckets={}
    for e in seeks:buckets.setdefault((e["frame"],e["id"]),[]).append(e["to"])
    retry_cycles=sum(abs(a-c)<.0002 and .0005<abs(a-b)<.08 for times in buckets.values() for a,b,c in zip(times,times[1:],times[2:]))
    actual_per_frame={}
    for e in seeks:actual_per_frame[e["frame"]]=actual_per_frame.get(e["frame"],0)+1
    excess=sum(max(0,count-len(active(n))) for n,count in actual_per_frame.items())
    return {"decoder_count":len(ids),"released":len(release),"seek_assignments":len(seeks),"seek_distance_seconds":distance(seeks),
            "overlap_seek_assignments":len(overlap_seeks),"overlap_seek_distance_seconds":distance(overlap_seeks),
            "overlap_distant_jumps":sum(abs(e["to"]-e["from"])>.5 for e in overlap_seeks),
            "extra_seek_assignments":excess,"retry_shaped_cycles":retry_cycles,
            "presentation_callbacks":sum(e["kind"]=="presented" for e in events)}

def trial(binary,data,p,label,lane_count,cancel=False):
    work=ROOT/label;copy_workspace(data,work)
    handle=native(binary,work);mem=[];mstop=threading.Event()
    def sample():
        process=psutil.Process(os.getpid())
        while not mstop.is_set():
            total=0
            for child in process.children(recursive=True):
                try:total+=child.memory_info().rss
                except (psutil.NoSuchProcess,psutil.AccessDenied):pass
            mem.append(total);mstop.wait(.25)
    monitor=threading.Thread(target=sample,daemon=True)
    try:
        assert fixture.state()["project"]==p,"A/B project changed"
        with sync_playwright() as pw:
            browser,page,outside,errors=browser_page(pw,True)
            page.wait_for_selector(f'.clip[data-id="{p["clips"][0]["id"]}"]')
            # Warm a known first preview; created-before-trace video is not
            # counted as a strict decoder, and cannot enter strict cache.
            first=fixture.tr(p,"Media")[0]
            fixture.preview(page,0,(320,180),fixture.frame(first["source_in"]),False)
            page.locator("#exportQuality").select_option("720p")
            page.wait_for_function("!document.querySelector('#export').disabled")
            monitor.start();page.evaluate("window.__beginDecoderTrace()")
            old=page.locator("#resultLink").get_attribute("href") or ""
            start=time.monotonic();page.locator("#export").click()
            if cancel:
                # Wait until both actual strict video elements exist, then
                # cancel. Neither lane may survive the terminal export path.
                page.wait_for_function("window.__decoderTrace.events.filter(e=>e.kind==='create').length===2",timeout=600000)
                page.locator("#cancelExport").click()
                page.wait_for_function("""()=>document.querySelector('#exportProgress').textContent==='Export cancelled' &&
                  new Set(window.__decoderTrace.events.filter(e=>e.kind==='release').map(e=>e.id)).size===2""",timeout=60000)
            terminal=terminate_state(page,old);elapsed=time.monotonic()-start
            page.wait_for_function("document.querySelector('#cancelExport').disabled")
            events=page.evaluate("window.__endDecoderTrace()")
            (ROOT/(label+"-seek-trace.json")).write_text(json.dumps(events))
            if not terminal["ok"] and not cancel:
                page.screenshot(path=str(ROOT/(label+"-export-error.png")))
                raise AssertionError(("native export stopped",terminal))
            if cancel:
                assert not terminal["ok"] and "cancel" in terminal["message"].lower(),terminal
                # The cancel button changes immediately, so require eventual
                # callback/source cleanup rather than assuming cancel click=saved.
                assert len({e["id"] for e in events if e["kind"]=="release"})==2,events[-20:]
                assert not list((work/"exports").glob("*.mp4"))
                assert not list((work/"frames").glob("*"))
                assert not outside and not errors and not Reject.blocked,(outside,errors,Reject.blocked)
                browser.close()
                return {"cancelled":True,"released":2,"seconds":elapsed}
            metrics=trace_metrics(events,p,lane_count);metrics["seconds"]=elapsed
            metrics["peak_aggregate_child_rss_bytes"]=max(mem or [0])
            assert not outside and not errors and not Reject.blocked,(outside,errors,Reject.blocked)
            movie=work/terminal["href"].lstrip("/")
            shutil.copyfile(movie,ROOT/(label+".mp4"));browser.close()
        # Independently decode all source barcodes + moving blend + audio.
        fixture.DATA=work;fixture.RAW_PATH=RAW
        metrics["decoded"]=mixed.all_decoded_checks(movie,p)
        metrics["audio"]=fixture.verify_audio(movie,p);assert metrics["audio"]["correlation"]>.99
        info=json.loads(subprocess.check_output(["ffprobe","-v","error","-show_entries","stream=codec_type,width,height,nb_frames","-of","json",str(movie)]))["streams"]
        v=next(s for s in info if s["codec_type"]=="video");assert (v["width"],v["height"],int(v["nb_frames"]))==(1280,720,450)
        subprocess.run(["ffmpeg","-v","error","-xerror","-i",str(movie),"-f","null","-"],check=True)
        (ROOT/(label+"-result.json")).write_text(json.dumps(metrics,indent=2))
        print(label,json.dumps(metrics),flush=True)
        return metrics
    finally:
        mstop.set()
        if monitor.is_alive():monitor.join()
        stop(handle)

def main():
    parser=argparse.ArgumentParser();parser.add_argument("baseline",type=pathlib.Path);parser.add_argument("candidate",type=pathlib.Path)
    parser.add_argument("--trials",type=int,default=3);parser.add_argument("--cancel",action="store_true")
    opt=parser.parse_args();assert 1<=opt.trials<=5
    binaries=[opt.baseline.resolve(),opt.candidate.resolve()]
    hashes={str(b):hashlib.sha256(b.read_bytes()).hexdigest() for b in binaries}
    originals=create_originals();print("Evidence",ROOT,"binaries",hashes,flush=True)
    prepared,p=prepare(binaries[0]);rows=[[],[]]
    for i in range(opt.trials):
        for k in ([0,1] if i%2==0 else [1,0]):
            rows[k].append(trial(binaries[k],prepared,p,f"{['baseline','lanes'][k]}-{i+1}",k+1))
    # Same original render, compare all 450 output frames, not only pictures.
    compare=[]
    for i in range(opt.trials):
        rgb=lambda path:np.frombuffer(fixture.ff("-i",path,"-an","-vf","scale=320:180:flags=area","-pix_fmt","rgb24","-threads",1,"-f","rawvideo","pipe:1"),np.uint8)
        a,b=rgb(ROOT/f"baseline-{i+1}.mp4"),rgb(ROOT/f"lanes-{i+1}.mp4")
        assert a.size==b.size==450*320*180*3
        # Bound scratch RAM: decode comparison frame-by-frame rather
        # than allocating entire signed-difference movies.
        a=a.reshape(450,-1);b=b.reshape(450,-1)
        mae=float(np.mean([np.abs(x.astype(np.int16)-y.astype(np.int16)).mean() for x,y in zip(a,b)]))
        assert mae<=2,mae;compare.append(mae)
    baseline=statistics.median(r["overlap_seek_distance_seconds"] for r in rows[0]);optimized=statistics.median(r["overlap_seek_distance_seconds"] for r in rows[1])
    assert baseline>0 and optimized<baseline*.25,(baseline,optimized)
    summary={"binaries":hashes,"rows":rows,"decoded_ab_mae":compare,"overlap_seek_distance_reduction":1-optimized/baseline,
             "median_seconds":[statistics.median(r["seconds"] for r in x) for x in rows]}
    if opt.cancel:summary["cancel"]=trial(binaries[1],prepared,p,"lanes-cancel",2,cancel=True)
    assert all(hashlib.sha256(pathlib.Path(k).read_bytes()).hexdigest()==v for k,v in originals.items()),"original fixtures changed"
    (ROOT/"ab-summary.json").write_text(json.dumps(summary,indent=2));print("PASS strict decoder lanes A/B",json.dumps(summary),flush=True)
if __name__=="__main__":main()
