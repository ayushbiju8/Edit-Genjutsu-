"""Verify direct rendering on real Chromium Canvas in both output orientations."""
from pathlib import Path
import os
from playwright.sync_api import sync_playwright

web = Path(__file__).resolve().parents[1] / 'web'
with sync_playwright() as pw:
    opts = {'args': ['--no-sandbox', '--disable-dev-shm-usage']}
    if os.environ.get('EG_CHROMIUM'):
        opts['executable_path'] = os.environ['EG_CHROMIUM']
    browser = pw.chromium.launch(**opts)
    page = browser.new_page()

    def route(r):
        name = r.request.url.rsplit('/', 1)[-1]
        if name in ('fact-card.mjs', 'motion.mjs'):
            r.fulfill(path=str(web / name), content_type='text/javascript')
        else:
            r.fulfill(body='<canvas></canvas>', content_type='text/html')

    page.route('http://fact-card.test/**', route)
    page.goto('http://fact-card.test/')
    result = page.evaluate("""async () => {
      const {drawFactCard,factCardAnchor,factCardBounds}=await import('./fact-card.mjs');
      const sample={track:'Graphics',style:'fact_card',text:'Population\\n13,400,000 people\\nWikidata · Q312',start:0,duration:2,motion:'none'};
      const c=document.querySelector('canvas');
      let report=[];
      for(const [W,H] of [[1080,1920],[1920,1080]]){
        c.width=W;c.height=H;
        const ctx=c.getContext('2d'),log=[];
        const real=ctx.fillText.bind(ctx);
        ctx.fillText=(s,x,y,w)=>{ log.push([s,ctx.measureText(s).width,w]); real(s,x,y,w) };
        const spec={canvasW:W,canvasH:H};
        const pixels=(t,clip=sample)=>{ctx.clearRect(0,0,W,H);drawFactCard(ctx,clip,t,30,spec);return c.toDataURL()};
        const start=pixels(0),enter=pixels(.17);log.length=0;
        const end=pixels(.8),shown=log.slice();
        const steady=pixels(1.5);
        const long='1234567890'.repeat(30);log.length=0;
        pixels(.8,{...sample,text:'Label\\n'+long+'\\nWikidata · Q312'});
        const exactLong=log.slice(1,-1).map(x=>x[0]).join('')===long;
        const fits=log.every(x=>x[1]<=x[2]+1);
        const on=factCardAnchor(sample,.8,30,spec);
        report.push([W,H,start!==enter,enter!==end,end===steady,shown.map(x=>x[0]).join('|')==='Population|13,400,000 people|Wikidata · Q312',exactLong,fits,on.x>0&&on.x<1&&on.y>0&&on.y<1]);
        const variants=[];
        for(const layout of ['hero','poster']){
          const clip={...sample,layout};
          log.length=0;const variantStart=pixels(0,clip),variantEnter=pixels(.17,clip);
          log.length=0;const variantEnd=pixels(.8,clip),rendered=log.slice();
          const variantSteady=pixels(1.5,clip),bounds=factCardBounds(clip,.8,30,spec);
          const earlyBounds=factCardBounds(clip,.04,30,spec);
          const wide=W>H;
          const inset=wide?(layout==='hero'?{x:.51,y:.10,w:.45,h:.80}:{x:.04,y:.10,w:.45,h:.80})
              :(layout==='hero'?{x:.07,y:.46,w:.86,h:.46}:{x:.07,y:.07,w:.86,h:.49});
          const separate=b=>b.x+b.width<=inset.x||inset.x+inset.w<=b.x||b.y+b.height<=inset.y||inset.y+inset.h<=b.y;
          const exactValue=rendered[0][0]==='Population'&&rendered.slice(1,-1).map(x=>x[0]).join(' ')==='13,400,000 people'&&rendered.at(-1)[0]==='Wikidata · Q312';
          const guard=rendered.every(x=>x[1]<=x[2]+1);
          const long='abcdefghijklmnopqrst'.repeat(6);log.length=0;
          pixels(.8,{...clip,text:'Label\\n'+long+'\\nWikidata · Q312'});
          const longExact=log.slice(1,-1).map(x=>x[0]).join('')===long&&log.every(x=>x[1]<=x[2]+1);
          variants.push(variantEnd);
          report.push([W,H,variantStart!==variantEnter,variantEnter!==variantEnd,variantEnd===variantSteady,exactValue,longExact,guard,separate(bounds)&&separate(earlyBounds)]);
        }
        report.push([W,H,variants[0]!==variants[1]]);
      }
      return report;
    }""")
    browser.close()
assert all(all(r[2:]) for r in result), result
print(result)
