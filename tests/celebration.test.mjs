import test from 'node:test';
import assert from 'node:assert/strict';
import {CELEBRATION_STYLES,celebrationStyle,celebrationState,celebrationAnchor,drawCelebration} from '../web/celebration.mjs';
const base={id:'0123456789abcdef0123456789abcdef',track:'Graphics',start:2,duration:4,motion:'none',scale:1,opacity:1,x:0,y:0,rotation:0,color:'#eac18a',text:'Make a wish'};
const sizes=[{canvasW:1080,canvasH:1920},{canvasW:1920,canvasH:1080}];
test('every authored native celebration style is deterministic, aspect-aware, animated and bounded',()=>{
 for(const style of Object.keys(CELEBRATION_STYLES))for(const spec of sizes){
  const c={...base,style};
  assert.ok(celebrationStyle(c));
  const a=celebrationState(c,3,30,spec),b=celebrationState(c,3.5,30,spec);
  assert.deepEqual(a,celebrationState(c,3,30,spec));
  assert.notDeepEqual(a.items,b.items);
  assert.equal(a.alpha,1);assert.ok(a.items.length<=26);
  assert.equal(a.W,spec.canvasW);assert.equal(a.H,spec.canvasH);
  for(const p of a.items){assert.ok(p.x>0&&p.x<a.W&&p.y>0&&p.y<a.H);assert.ok(p.alpha>=0&&p.alpha<=1)}
  const anchor=celebrationAnchor(c,3,30,spec);
  assert.deepEqual(anchor,{x:a.anchor.x/a.W,y:a.anchor.y/a.H});
  assert.equal(celebrationState(c,6,30,spec),null);
  assert.equal(celebrationAnchor(c,2,30,spec),null);
  assert.ok(celebrationState(c,2.1,30,spec).alpha<1);
  assert.ok(celebrationState(c,5.9,30,spec).alpha<1);
 }
});
test('authored opacity keyframe alpha is not multiplied by another envelope; transforms and cursor stay aligned',()=>{
 const c={...base,style:'celebrate_sticker',opacity:1,x:100,y:-20,scale:1.2,rotation:14,
  keyframes:[{property:'opacity',frame:0,value:.4},{property:'opacity',frame:120,value:.4}]};
 for(const spec of sizes){const s=celebrationState(c,2.05,30,spec);assert.equal(s.alpha,.4);
  const an=celebrationAnchor(c,2.05,30,spec);assert.ok(Math.abs(an.x-(s.anchor.x+100)/s.W)<1e-9);assert.ok(Math.abs(an.y-(s.anchor.y-20)/s.H)<1e-9);
  assert.equal(s.m.s,1.2);assert.equal(s.m.rotation,14*Math.PI/180);
 }
});
test('only Graphics celebration clips, not diagrams/media, and sticker text is bounded',()=>{
 const c={...base,style:'celebrate_sticker',text:'long '.repeat(30)};
 assert.equal(celebrationState(c,3,30,sizes[0]).items[0].text.length,24);
 assert.equal(celebrationState({...c,track:'Media'},3),null);
 assert.equal(celebrationState({...c,diagram:{}},3),null);
 assert.equal(celebrationState({...c,graphic:{}},3),null);
});
test('drawCelebration uses actual transform and restores context',()=>{
 const c={...base,style:'celebrate_confetti',x:27,y:14,scale:.8,rotation:10,opacity:.6};
 const calls=[],ctx=new Proxy({},{
  get(o,k){return o[k]??((...args)=>calls.push([k,...args]))},
  set(o,k,v){o[k]=v;calls.push([k,v]);return true}
 });
 const s=celebrationState(c,3,30,sizes[1]);drawCelebration(ctx,c,3,30,sizes[1]);
 assert.deepEqual(calls.slice(0,5),[['save'],['translate',s.anchor.x+27,s.anchor.y+14],['rotate',10*Math.PI/180],['scale',.8,.8],['translate',-s.anchor.x,-s.anchor.y]]);
 assert.equal(calls.filter(c=>c[0]==='save').length,calls.filter(c=>c[0]==='restore').length);
 assert.ok(calls.some(c=>c[0]==='globalAlpha'&&c[1]>.05&&c[1]<.6));
});
