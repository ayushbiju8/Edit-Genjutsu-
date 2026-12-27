"""Actual Chromium Canvas opening-photo test with native cfg(test) fixtures.

Run the ignored fact_explainer::tests::emit_native_browser_fixtures and provide
synthetic original PNGs under its media dirs. No external requests or manual
timeline generation; this tests the exact planner-authored opening geometry.
"""
import json, os
from pathlib import Path
from playwright.sync_api import sync_playwright

root = Path(os.environ["EG_FACT_FIXTURE_DIR"]).resolve()
web = Path(__file__).resolve().parents[1] / "web"
with sync_playwright() as pw:
    opts = {"args": ["--no-sandbox", "--disable-dev-shm-usage"]}
    if os.environ.get("EG_CHROMIUM"):
        opts["executable_path"] = os.environ["EG_CHROMIUM"]
    browser = pw.chromium.launch(**opts)
    page = browser.new_page()
    active = root / "portrait-photo"
    def route(r):
        path = r.request.url.split("http://fact-opener.test/", 1)[-1]
        if path in ("presentation.mjs", "motion.mjs", "typography.mjs", "effects.mjs"):
            r.fulfill(path=str(web / path), content_type="text/javascript")
        elif path.startswith("media/") and "/" not in path[6:]:
            r.fulfill(path=str(active / path), content_type="image/png")
        else:
            r.fulfill(body="<canvas></canvas>", content_type="text/html")
    page.route("http://fact-opener.test/**", route)
    page.goto("http://fact-opener.test/")
    for name in ("portrait-photo", "landscape-photo"):
        active = root / name
        p = json.loads((active / "project.json").read_text())
        out = page.evaluate("""async p => {
          const {presentationLayout,drawCinemaBackdrop}=await import('./presentation.mjs');
          const {drawSource}=await import('./effects.mjs');
          const {drawTypography}=await import('./typography.mjs');
          const {motion,frameContains}=await import('./motion.mjs');
          const t=1.5, scene=p.clips.find(c=>c.track==='Scenes'&&frameContains(c,t));
          const media=p.clips.find(c=>c.track==='Media'&&frameContains(c,t));
          const graphics=p.clips.filter(c=>c.track==='Graphics'&&frameContains(c,t));
          const W=p.width,H=p.height,c=document.querySelector('canvas');c.width=W;c.height=H;
          const ctx=c.getContext('2d');
          const spec=presentationLayout(scene,{labelY:285,titleY:405,titleX:540,align:'center',size:125,lines:3,width:850,
              mediaY:1060,mediaScale:1,graphicY:1450,captionY:1610,underline:700},p);
          const image=new Image();image.src=p.assets.find(a=>a.id===media.asset_id).url;await image.decode();
          drawCinemaBackdrop(ctx,scene,spec);drawSource(ctx,image,media,t,p.fps,spec,scene.color,W);
          const before=ctx.getImageData(0,0,W,H).data;
          const actual=[];const real=ctx.fillText.bind(ctx);
          ctx.fillText=(s,x,y,w)=>{actual.push(s);real(s,x,y,w)};
          for(const g of graphics){
            const m=motion(g,t,p.fps);ctx.save();ctx.globalAlpha=m.alpha;
            ctx.translate((spec.canvasW||1080)/2+m.x,spec.graphicY+m.y);
            ctx.scale(m.s,m.s);ctx.rotate(-.05+m.rotation);
            const layout=drawTypography(ctx,g,t,p.fps,spec,0,0,true);
            if(!layout.fits)throw Error("opening typography overflow");
            ctx.restore();
          }
          const after=ctx.getImageData(0,0,W,H).data,box=media.effects.inset;
          const loX=Math.ceil(box.x*W),hiX=Math.floor((box.x+box.width)*W);
          const loY=Math.ceil(box.y*H),hiY=Math.floor((box.y+box.height)*H);
          let changed=0,inPhoto=0,x1=W,y1=H,x2=0,y2=0;
          for(let y=0;y<H;y++)for(let x=0;x<W;x++){
            let i=(y*W+x)*4;
            if(before[i]===after[i]&&before[i+1]===after[i+1]&&before[i+2]===after[i+2])continue;
            changed++;if(x>=loX&&x<hiX&&y>=loY&&y<hiY)inPhoto++;
            x1=Math.min(x1,x);x2=Math.max(x2,x);y1=Math.min(y1,y);y2=Math.max(y2,y);
          }
          return {actual,changed,inPhoto,bounds:[x1,y1,x2,y2],W,H,expected:graphics.map(g=>g.text).join(' ')};
        }""",p)
        assert " ".join(out["actual"]) == out["expected"], out
        assert out["changed"] > 1000 and out["inPhoto"] == 0, out
        x1,y1,x2,y2=out["bounds"]
        assert x1>0 and y1>0 and x2<out["W"]-1 and y2<out["H"]-1, out
        print(name,out,flush=True)
    browser.close()
