import test from 'node:test';
import assert from 'node:assert/strict';
import {diagramPreset,validateDiagram,reveal,diagramAnchor,fitDiagramLabel} from '../web/diagram.mjs';
import {graphicLayers} from '../web/graphics.mjs';
test('typed bounded template and invalid geometry/color/label',()=>{
 const d=diagramPreset(60).spec;
 assert.equal(d.primitives.length,11);
 assert.equal(validateDiagram(d),d);
 for(const [k,v] of [['fill','url(evil)'],['x',-1],['kind','html'],['text','invalid'],['enter_frames',61]]){
  const bad=structuredClone(d);bad.primitives[0][k]=v;assert.throws(()=>validateDiagram(bad));
 }
});
test('frame reveal preserves split phase; diagram layer participates in Graphics ordering',()=>{
 const p=diagramPreset(60).spec.primitives[3],d=diagramPreset(60).spec;
 const c={track:'Graphics',start:0,duration:2,motion:'none',diagram:d};
 const r={...c,start:1,duration:1,motion_offset:1};
 assert.equal(reveal(p,c,1.2,30),reveal(p,r,1.2,30));
 assert.equal(reveal(p,c,0,30),0);assert.equal(reveal(p,c,1.5,30),1);
 const upper={...c,diagram:{...d,layer:4}},lower={...c,diagram:{...d,layer:-1}};
 assert.deepEqual(graphicLayers([upper,lower],1),[lower,upper]);
 assert.ok(diagramAnchor(c,1.5,30));
});

test('measured label fit checks width, box height and animated clip scale',()=>{
 const ctx={font:'',save(){this.old=this.font},restore(){this.font=this.old},measureText(text){return {width:parseFloat(this.font.split(' ')[1])*text.length*.5}}};
 const p={x:.2,y:.2,x2:.8,y2:.3,font_size:40,text:'Native diagram'};
 assert.equal(fitDiagramLabel(ctx,p).effective,40);
 assert.equal(fitDiagramLabel(ctx,{...p,font_size:24},1.5).readable,true);
 assert.equal(fitDiagramLabel(ctx,{...p,x2:.235}).readable,false);
 assert.equal(fitDiagramLabel(ctx,{...p,y2:.225},.5).readable,false);
});

test('entry styles are typed, backward compatible and kind constrained',()=>{
 const d=diagramPreset(90).spec;
 assert.equal(validateDiagram(d),d);
 d.primitives[0].reveal_style='wipe';d.primitives[1].reveal_style='lift';
 assert.equal(validateDiagram(d),d);
 for(const [i,style] of [[0,'lift'],[1,'wipe'],[0,'arbitrary_script']]){
  const bad=structuredClone(d);bad.primitives[i].reveal_style=style;
  assert.throws(()=>validateDiagram(bad));
 }
});
