"""Actual native Canvas preview/export renderer for data-dense portrait cards.

All values and labels are original synthetic fixtures; no model, media or
external requests are made. The module under test is served by interception.
"""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

web=Path(__file__).resolve().parents[1]/"web"
with sync_playwright() as pw:
    opt={"headless":True,"args":["--no-sandbox","--disable-dev-shm-usage"]}
    if os.environ.get("EG_CHROMIUM"):opt["executable_path"]=os.environ["EG_CHROMIUM"]
    b=pw.chromium.launch(**opt)
    page=b.new_page()
    def route(r):
        name=r.request.url.rsplit("/",1)[-1]
        if name in ("graphics.mjs","motion.mjs","typography.mjs"):
            r.fulfill(path=str(web/name),content_type="text/javascript")
        else:r.fulfill(body="<canvas></canvas>",content_type="text/html")
    page.route("http://graphic-fixture.test/**",route)
    page.goto("http://graphic-fixture.test/")
    result=page.evaluate("""async()=>{
      const {graphicPreset,validateGraphic,portraitLayout,portraitRowGeometry,drawGraphic,numberLabel,readableAccent}=
        await import('./graphics.mjs');
      const c=document.querySelector('canvas');c.width=1080;c.height=1920;
      const ctx=c.getContext('2d'),draw=ctx.fillText.bind(ctx),calls=[];
      ctx.fillText=(s,x,y,...args)=>{
        const m=ctx.measureText(s),tr=ctx.getTransform();
        calls.push({text:s,size:Number(ctx.font.match(/([0-9]+)px/)[1])*tr.a,
          x1:tr.a*(x-m.actualBoundingBoxLeft)+tr.e,x2:tr.a*(x+m.actualBoundingBoxRight)+tr.e,
          y1:tr.d*(y-m.actualBoundingBoxAscent)+tr.f,y2:tr.d*(y+m.actualBoundingBoxDescent)+tr.f});
        return draw(s,x,y,...args);
      };
      const close=(a,b,tol=4)=>Math.max(...a.slice(0,3).map((v,i)=>Math.abs(v-b[i])))<=tol;
      const color=h=>[1,3,5].map(i=>parseInt(h.slice(i,i+2),16));
      const report=[];
      const cases=[
       {items:[{label:'Test A',value:0},{label:'Test B',value:25.25}],expected:'rows'},
       {items:[{label:'Test A',value:25},{label:'Test B',value:75}],unit:'%',expected:'columns'},
       {items:[{label:'Test A',value:25.25},{label:'Test B',value:50.5},{label:'Test C',value:100.75}]},
       {items:[0,25.25,50.5,100.75].map((value,i)=>({label:'Test '+(i+1),value})),expected:'rows'},
       {items:[1000000000,749999999.99,499999999.98,249999999.97].map((value,i)=>({label:'W'.repeat(19)+(i+1),value})),expected:'rows'},
       {items:[0,0,.01,.02].map((value,i)=>({label:'Fraction '+(i+1),value}))},
       {items:[0,0,0,0].map((value,i)=>({label:'Zero '+(i+1),value}))},
       {items:[1000000000,749999999.99,499999999.98].map((value,i)=>({label:'Wide scale sample '+(i+1),value})),expected:'rows'}
      ];
      for(const [i,f] of cases.entries()){
        const g={...graphicPreset('graphic:portrait_columns').spec,width:.86,unit:f.unit||'units / year',
          source:'User-supplied · unverified; row sources in credits',
          subtitle:'Original synthetic test · common metric',entry_frames:12,entry_ease:'linear',items:f.items};
        const clip={id:'card',track:'Graphics',graphic:g,text:'Measured throughput comparison',color:'#ffb049',
          start:0,duration:5,motion:'none',scale:1,opacity:1,x:0,y:0,rotation:0};
        validateGraphic(g,clip.text);
        const l=portraitLayout(ctx,clip,g);
        if(!l.legible||f.expected&&l.mode!==f.expected)throw Error('unexpected fit '+i+JSON.stringify(l));
        function frame(t){ctx.clearRect(0,0,1080,1920);calls.length=0;drawGraphic(ctx,clip,t,30,true);return c.toDataURL()}
        frame(.4);
        const scale=g.width*1080/760,card={x1:540-380*scale,x2:540+380*scale,y1:960-590*scale,y2:960+590*scale};
        const outside=calls.filter(x=>x.size<28-.01||x.x1<card.x1||x.x2>card.x2||x.y1<card.y1||x.y2>card.y2);
        if(outside.length)throw Error('text outside/under min '+i+JSON.stringify(outside));
        const overlap=[];
        for(let a=0;a<calls.length;a++)for(let j=a+1;j<calls.length;j++){
          const x=calls[a],y=calls[j],iw=Math.min(x.x2,y.x2)-Math.max(x.x1,y.x1),ih=Math.min(x.y2,y.y2)-Math.max(x.y1,y.y1);
          if(iw>1&&ih>1)overlap.push([x.text,y.text,iw,ih]);
        }
        if(overlap.length)throw Error('text overlap '+i+JSON.stringify(overlap));
        const texts=calls.map(x=>x.text);
        if(!g.items.every(x=>texts.includes(numberLabel(x.value))))throw Error('exact number absent '+i);
        const verifyDrawnText=fit=>fit.lines.every(s=>texts.includes(s));
        if(![l.title,l.subtitle,l.source,...l.categories].every(verifyDrawnText))throw Error('text absent '+i);
        const compact=s=>s.replace(/\\s+/g,'');
        if(!g.items.every((x,i)=>compact(l.categories[i].lines.join(''))===compact(x.label)))throw Error('label changed '+i);
        const p=l.mode==='rows',pixel=[];
        if(p){
          const geom=portraitRowGeometry(g,l);
          if(l.axis[0].fit.lines[0]!=='0'||l.axis[1].fit.lines[0]!==numberLabel(geom.max))throw Error('axis untruthful '+i);
          for(const mult of [0,.5,1]){
            frame(mult*.4);
            const counts=[];
            for(const row of geom.bars){
              const x0=Math.round(540+geom.left*scale),x1=Math.round(540+geom.right*scale);
              const y=Math.round(960+(row.y+row.height/2)*scale);
              const col=color(row.value===Math.max(...g.items.map(q=>q.value))?readableAccent(clip.color,'#171f2a'):'#4acec8');
              let n=0;for(let x=x0;x<x1;x++)if(close([...ctx.getImageData(x,y,1,1).data],col))n++;
              const wanted=Math.round(row.width*scale*mult);
              if(Math.abs(n-wanted)>3)throw Error('pixel proportion '+i+' '+mult+' '+n+'!='+wanted);
              counts.push(n)
            }pixel.push(counts)
          }
        }
        const settled=frame(.4),repeated=frame(1.2);
        if(settled!==repeated||(g.items.some(x=>x.value>0)&&frame(.2)===settled))throw Error('frame deterministic/reveal '+i);
        const small={...clip,scale:.5};let rejected=false;
        try{drawGraphic(ctx,small,.4,30,true)}catch(e){rejected=e.message.includes('below 28 logical px')}
        if(!rejected)throw Error('tiny text was accepted '+i);
        report.push({case:i,rows:g.items.length,mode:l.mode,textBoundsChecked:calls.length,pixelCounts:pixel});
      }
      return report;
    }""")
    b.close()
print("PASS native actual Canvas exact data, full text bounds, minimum 28px, zero/half/full bar widths, seek determinism:",result)
