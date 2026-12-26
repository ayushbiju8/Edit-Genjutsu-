import test from 'node:test';
import assert from 'node:assert/strict';
import {sceneBoundary,transitionAt,drawSceneTransition} from '../web/transitions.mjs';
const clip=(id,start,duration,frames=0,kind='dip_black')=>({id,track:'Scenes',start,duration,transition:{kind:frames?kind:'cut',frames}});
test('dip ramps around exact cut; project times remain unchanged at all supported FPS',()=>{
 for(const fps of [24,25,30]){
  const c=clip('b',1,1,6);const p={fps,clips:[clip('a',0,1),c]};
  assert.equal(sceneBoundary(p,c).half,6);
  assert.equal(transitionAt(p,(fps-6)/fps),null);
  assert.equal(transitionAt(p,(fps-3)/fps).alpha,.5);
  assert.equal(transitionAt(p,1).alpha,1);
  assert.equal(transitionAt(p,(fps+3)/fps).alpha,.5);
  assert.equal(transitionAt(p,(fps+6)/fps),null);
 }
});
test('short scenes clamp the transition and adjacent dips do not overlap',()=>{
 const p={fps:30,clips:[clip('a',0,1),clip('b',1,4/30,60),clip('c',34/30,1,60,'dip_white')]};
 assert.equal(sceneBoundary(p,p.clips[1]).half,2);
 assert.equal(sceneBoundary(p,p.clips[2]).half,2);
 assert.equal(transitionAt(p,32/30),null);
 assert.equal(transitionAt(p,34/30).color,'#ffffff');
});
test('gaps, overlaps and ambiguous neighbors are inactive; legacy clip hard cuts',()=>{
 const c=clip('b',1,1,12); const p={fps:30,clips:[{id:'a',track:'Scenes',start:0,duration:.9},c]};
 assert.equal(sceneBoundary(p,c),null);
 p.clips[0].duration=1;assert.equal(transitionAt(p,1).alpha,1);
 p.clips.push(clip('overlap',.9,.3));assert.equal(transitionAt(p,1),null);
 p.clips.pop();p.clips.push(clip('second_prev',.5,.5));assert.equal(transitionAt(p,1),null);
});
test('painter covers the complete Canvas at cut and restores state',()=>{
 const ops=[];const ctx={save:()=>ops.push('save'),restore:()=>ops.push('restore'),setTransform:(...v)=>ops.push(v),fillRect:(...v)=>ops.push(v)};
 const p={fps:30,clips:[clip('a',0,1),clip('b',1,1,6,'dip_white')]};
 drawSceneTransition(ctx,{width:540,height:960},p,1);
 assert.deepEqual(ops,['save',[1,0,0,1,0,0],[0,0,540,960],'restore']);
 assert.equal(ctx.globalAlpha,1);assert.equal(ctx.fillStyle,'#ffffff');
});
import {isCompositeTransition,opposingBoundaryFrame,drawCompositeTransition} from '../web/transitions.mjs';
test('composite modes use eased centered timing and exact opposing boundary samples',()=>{
 for(const kind of ['wipe_left','push_up','split_reveal'])for(const fps of [24,25,30]){
  const c=clip('b',1,1,6,kind),p={fps,clips:[clip('a',0,1),c]};
  const before=transitionAt(p,(fps-3)/fps),mid=transitionAt(p,1),after=transitionAt(p,(fps+3)/fps);
  assert.ok(isCompositeTransition(before));assert.equal(before.phase,.15625);assert.equal(mid.phase,.5);assert.equal(after.phase,.84375);
  assert.equal(opposingBoundaryFrame(before),fps);assert.equal(opposingBoundaryFrame(mid),fps-1);assert.equal(opposingBoundaryFrame(after),fps-1);
  assert.equal(transitionAt(p,(fps-6)/fps),null);assert.equal(transitionAt(p,(fps+6)/fps),null);
  const short=clip('short',1,2/fps,60,kind);assert.equal(sceneBoundary({fps,clips:[clip('a',0,1),short]},short).half,1);
 }
});
test('composite paints actual two sources with integer edges and no color overlay',()=>{
 const out={},inc={},ops=[],ctx={save:()=>ops.push('save'),restore:()=>ops.push('restore'),setTransform:()=>{},drawImage:(...x)=>ops.push(x)};
 const canvas={width:540,height:960};
 drawCompositeTransition(ctx,canvas,{kind:'wipe_left',phase:.5},out,inc);
 assert.deepEqual(ops,['save',[out,0,0,540,960],[inc,270,0,270,960,270,0,270,960],'restore']);ops.length=0;
 drawCompositeTransition(ctx,canvas,{kind:'push_up',phase:.5},out,inc);
 assert.deepEqual(ops,['save',[out,0,-480,540,960],[inc,0,480,540,960],'restore']);ops.length=0;
 drawCompositeTransition(ctx,canvas,{kind:'split_reveal',phase:.5},out,inc);
 assert.deepEqual(ops,['save',[out,0,0,540,960],[inc,135,0,270,960,135,0,270,960],'restore']);
});
