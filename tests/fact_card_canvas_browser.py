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
      const {drawFactCard,factCardAnchor}=await import('./fact-card.mjs');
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
      }
      return report;
    }""")
    browser.close()
assert all(all(r[2:]) for r in result), result
print(result)
