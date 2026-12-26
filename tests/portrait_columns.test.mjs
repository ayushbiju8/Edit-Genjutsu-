import test from 'node:test';
import assert from 'node:assert/strict';
import {graphicPreset,graphicHeight,validateGraphic,portraitGeometry,portraitFit,portraitLayout,portraitScaleMaximum} from '../web/graphics.mjs';
const c=()=>({text:'SALES DOUBLED',scale:1,graphic:{...graphicPreset('graphic:portrait_columns').spec,items:[{label:'1986',value:20000},{label:'1987',value:40000}],unit:'units sold',subtitle:'India / RX100',source:'Yamaha News No. 241 (1988), p. 2',width:.86}});
const ctx={font:'',measureText(s){const n=Number(this.font.match(/(\d+)px/)[1]),width=[...s].length*n*.55;return{width,actualBoundingBoxLeft:0,actualBoundingBoxRight:width}}};
test('typed optional layout and source, legacy geometry unchanged',()=>{
 const {text,graphic}=c();assert.equal(graphicHeight(graphic),1180);assert(validateGraphic(graphic,text));
 const legacy=graphicPreset('graphic:comparison').spec;assert.equal(graphicHeight(legacy),278);assert.equal(legacy.layout,undefined);
 for(const bad of [{layout:'surprise'},{kind:'metric'},{width:.65},{anchor_y:.9},{source:'x'.repeat(85)}])assert.throws(()=>validateGraphic({...graphic,...bad},text));
 assert.throws(()=>validateGraphic({...graphic,layout:'horizontal'},text));
});
test('zero-based exact proportions and seekable reveal',()=>{
 const {graphic}=c(),a=portraitGeometry(graphic),m=portraitGeometry(graphic,.5),z=portraitGeometry(graphic,0);
 assert.equal(a.max,40000);assert.equal(a.bars[1].height,535);assert.equal(a.bars[0].height,267.5);
 assert.equal(m.bars[0].height,133.75);assert.equal(m.bars[1].height,267.5);assert(z.bars.every(b=>b.height===0));
 assert(a.bars.every(b=>b.y+b.height===a.baseline));
 assert.deepEqual(portraitGeometry(graphic,.5),m);
 graphic.items=[{label:'Zero',value:0},{label:'Decimal',value:.4}];assert.equal(portraitScaleMaximum(graphic),.4);assert.equal(portraitGeometry(graphic).bars[0].height,0);
 graphic.unit='%';assert.equal(portraitScaleMaximum(graphic),100);
});
test('all text fitted and no hidden ellipsis; unreadable text flagged',()=>{
 const clip=c(),l=portraitLayout(ctx,clip,clip.graphic);assert(l.legible);assert.deepEqual(l.values.map(v=>v.lines[0]),['20,000','40,000']);
 assert(l.source.lines.join(' ').includes('Yamaha News'));
 const too=portraitFit(ctx,'A very long label without abbreviation',45,42,28,1,800);
 assert.equal(too.lines.join(' '),'A very long label without abbreviation');assert.equal(too.legible,false);
 const full=portraitFit(ctx,'First long label',112,35,20,2,800);assert(full.legible);assert.equal(full.lines.join(' ').replace(/\s+/g,''),'Firstlonglabel');
});
