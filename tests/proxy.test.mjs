import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chooseSource,seekTarget,expectedVideoFrame} from '../web/proxy.mjs';
test('proxy is preview-only, original stays authoritative for export',()=>{
 const asset={kind:'video',url:'/media/original.webm'},ready={status:'ready',url:'/proxies/preview.webm'};
 assert.deepEqual(chooseSource(asset,false,ready),{url:ready.url,proxy:true});
 assert.deepEqual(chooseSource(asset,true,ready),{url:asset.url,proxy:false});
 assert.deepEqual(chooseSource(asset,false,ready,false),{url:asset.url,proxy:false});
 assert.deepEqual(chooseSource(asset,false,ready,true,true),{url:asset.url,proxy:false});
 assert.deepEqual(chooseSource(asset,false,{status:'encoding'}),{url:asset.url,proxy:false});
});
test('seek clips into available source time without crossing final frame',()=>{
 assert.ok(Math.abs(seekTarget(2,.7)-.701)<1e-9);
 assert.equal(seekTarget(2,-1),0);
 assert.ok(seekTarget(2,2.5)<2 && seekTarget(2,2.5)>1.99);
 assert.ok(seekTarget(.0001,1)>0);
 assert.throws(()=>seekTarget(NaN,1));assert.throws(()=>seekTarget(1,NaN));
});

test('strict timing distinguishes real VFR repeated intervals from stale source frames',()=>{
 const timing={origin:0,pts:[0,.066667,.1,.2]};
 assert.equal(expectedVideoFrame(timing,.001).pts,0);
 assert.equal(expectedVideoFrame(timing,.034333).pts,0);
 assert.equal(expectedVideoFrame(timing,.067667).pts,.066667);
 assert.equal(expectedVideoFrame(timing,.101).pts,.1);
 assert.equal(expectedVideoFrame(timing,.199).pts,.1);
 assert.ok(Object.isFrozen(timing)&&Object.isFrozen(timing.pts));
 const lead={origin:0,pts:[.4,.433333]};
 assert.throws(()=>expectedVideoFrame(lead,.1),/precedes/);
 assert.equal(expectedVideoFrame(lead,.401).pts,.4);
});
test('strict timing rejects absent, unsorted, duplicate and invalid metadata',()=>{
 for(const timing of [null,{}, {origin:0,pts:[]},{origin:0,pts:[0,.5,.1]},{origin:0,pts:[0,0]},{origin:0,pts:[0,NaN]},{origin:NaN,pts:[0,.033]}]){
  assert.throws(()=>expectedVideoFrame(timing,.001));
 }
});

const rawId='a'.repeat(32),referenceId='b'.repeat(32);
const rawAsset={id:rawId,kind:'video',name:'Original raw',url:'/media/'+rawId+'.mp4',duration:60};
const refAsset={id:referenceId,kind:'video',name:'Reference analysis only',url:'/media/'+referenceId+'.mp4',duration:12};
function laneProject(ranges,fps=30){
 const clips=ranges.map(([id,start,end,source],i)=>({id,track:'Media',asset_id:rawId,start:start/fps,duration:(end-start)/fps,source_in:(source??i*100)/fps}));
 return {fps,duration:Math.max(...ranges.map(x=>x[2]))/fps,assets:[rawAsset,refAsset],reference_edit:{raw_asset_id:rawId,reference_asset_id:referenceId},clips};
}

test('strict reference decoder lanes reuse two half-open interval slots only for real overlaps',async()=>{
 const {referenceDecoderLanes}=await import('../web/proxy.mjs');
 for(const fps of [24,25,30]){
  const p=laneProject([['a',0,100,0],['b',87,200,400],['c',187,300,800],['d',300,400,1200]],fps);
  const prior=JSON.stringify(p);
  assert.deepEqual([...referenceDecoderLanes(p)],[['a',0],['b',1],['c',0],['d',0]]);
  assert.equal(JSON.stringify(p),prior,'gate cannot modify project');
  assert.equal(referenceDecoderLanes(laneProject([['a',0,100],['b',100,200]],fps)),null);
  assert.equal(referenceDecoderLanes(laneProject([['a',0,200],['b',30,120],['c',60,150]],fps)),null);
  const reordered=laneProject([['c',187,300],['b',87,200],['a',0,100]],fps);
  assert.deepEqual([...referenceDecoderLanes(reordered)],[['a',0],['b',1],['c',0]]);
 }
});

test('strict decoder lane gate rejects other modes, assets, fractional/core overflow and scene composites',async()=>{
 const {referenceDecoderLanes}=await import('../web/proxy.mjs');
 const fixture=()=>structuredClone(laneProject([['one',0,120],['two',107,240]],30));
 for(const change of [
  p=>delete p.reference_edit,
  p=>p.reference_edit.reference_asset_id=rawId,
  p=>p.reference_edit.raw_asset_id='wrong',
  p=>p.assets.push({...rawAsset}),
  p=>p.assets[0].url='https://example.org/x.mp4',
  p=>p.assets[0].url='/media/'+referenceId+'.mp4',
  p=>p.assets[0].source={},
  p=>p.assets[0].efhub_capture={},
  p=>p.assets[0].voiceover={},
  p=>p.assets[0].kind='image',
  p=>p.clips[1].asset_id=referenceId,
  p=>p.clips.push({id:'unrelated',track:'Media',asset_id:'',start:0,duration:1,source_in:0}),
  p=>p.clips[1].start+=.01,
  p=>p.clips[1].source_in+=.01,
  p=>p.clips[1].duration+=.01,
  p=>p.clips[1].duration=0,
  p=>p.clips[1].source_in=59,
  p=>p.clips[1].id='one',
  p=>p.clips.push({id:'scene',track:'Scenes',transition:{kind:'wipe_left',frames:8}}),
  p=>p.clips.push({id:'scene',track:'Scenes',transition:{kind:'dip_black',frames:8}}),
  p=>p.fps=60,
  p=>p.duration=3,
  p=>p.clips.push(null)
 ]){
  const p=fixture();change(p);assert.equal(referenceDecoderLanes(p),null,JSON.stringify(p));
 }
 const good=fixture();good.clips.push({id:'scene',track:'Scenes',transition:{kind:'cut',frames:0}});
 assert.deepEqual([...referenceDecoderLanes(good)],[['one',0],['two',1]]);
});

test('strict decoder lane cache uses one extra original video only; release clears callbacks and both sources',async()=>{
 const {loadVisualAsset,releaseVisualCache}=await import('../web/proxy.mjs');
 const oldVideo=globalThis.HTMLVideoElement,oldDoc=globalThis.document,created=[];
 let failNext=false;
 class FakeVideo{
  tagName='VIDEO';readyState=0;listeners=new Map();callbacks=new Set();paused=false;cleared=false;loads=0;_src='';
  addEventListener(n,h){this.listeners.set(n,h)}
  removeEventListener(n,h){if(this.listeners.get(n)===h)this.listeners.delete(n)}
  requestVideoFrameCallback(){this.callbacks.add(1);return 1}
  cancelVideoFrameCallback(id){this.callbacks.delete(id)}
  set src(value){this._src=value;const fail=failNext;failNext=false;queueMicrotask(()=>{this.readyState=fail?0:2;this.listeners.get(fail?'error':'loadeddata')?.()})}
  get src(){return this._src}
  pause(){this.paused=true}
  removeAttribute(n){if(n==='src'){this._src='';this.cleared=true;}}
  load(){this.loads++}
 }
 globalThis.HTMLVideoElement=FakeVideo;globalThis.document={createElement(tag){assert.equal(tag,'video');const v=new FakeVideo();created.push(v);return v},getElementById(){return null}};
 try{
  const cache=new Map();
  const a=await loadVisualAsset(rawAsset,true,cache,0);
  const b=await loadVisualAsset(rawAsset,true,cache,1);
  assert.notEqual(a,b);assert.equal(a.src,rawAsset.url);assert.equal(b.src,rawAsset.url);assert.equal(cache.size,2);
  assert.equal(await loadVisualAsset(rawAsset,true,cache,0),a);
  assert.equal(await loadVisualAsset(rawAsset,true,cache,1),b);
  await assert.rejects(loadVisualAsset(rawAsset,true,cache,2),/Invalid strict/);
  await assert.rejects(loadVisualAsset(rawAsset,false,cache,1),/Invalid strict/);
  assert.equal(cache.size,2);assert.equal(created.length,2);
  // Same finally cleanup used by successful, aborted and failed strict exports.
  releaseVisualCache(cache);assert.equal(cache.size,0);
  for(const v of [a,b])assert.ok(v.paused&&v.cleared&&v.loads===1&&v.callbacks.size===0);
  const after=await loadVisualAsset(rawAsset,true,cache,0);assert.notEqual(after,a);
  failNext=true;
  try{await assert.rejects(loadVisualAsset(rawAsset,true,cache,1),/cannot decode for export/)}
  finally{releaseVisualCache(cache);}
  assert.equal(cache.size,0);
  for(const v of created)assert.ok(v.paused&&v.cleared&&v.loads===1&&v.callbacks.size===0);
 }finally{
  if(oldVideo===undefined)delete globalThis.HTMLVideoElement;else globalThis.HTMLVideoElement=oldVideo;
  if(oldDoc===undefined)delete globalThis.document;else globalThis.document=oldDoc;
 }
});
