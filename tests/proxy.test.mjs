import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chooseSource,seekTarget,expectedVideoFrame,strictSeekWaitRemaining,strictSeekRecoveryTarget,seekVideo,strictFrameWithFreshDecoder} from '../web/proxy.mjs';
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

test('strict seek extends only a pending original decode and still has a hard deadline',()=>{
 assert.equal(strictSeekWaitRemaining(4000,true,1),8000);
 assert.equal(strictSeekWaitRemaining(8500,true,1),3500);
 assert.equal(strictSeekWaitRemaining(12000,true,1),0);
 assert.equal(strictSeekWaitRemaining(4000,false,4),0);
 assert.equal(strictSeekWaitRemaining(9500,false,4),0);
 assert.equal(strictSeekWaitRemaining(NaN,true,1),0);
});
test('strict recovery avoids wanted, displayed, last observed and prior confirmed intervals',()=>{
 const timing={origin:0,pts:[0,.04,.08,.12,.16,.20,.24]};
 const expected=expectedVideoFrame(timing,.121);
 const alt=strictSeekRecoveryTarget(timing,.28,expected,3,.16,.08);
 assert.equal(alt.expected.index,5);
 assert.ok(alt.target>.20&&alt.target<.24);
 assert.equal(strictSeekRecoveryTarget(timing,.28,expected,4,.20,.08).expected.index,1);
 assert.equal(strictSeekRecoveryTarget(timing,.28,expected,3,.159,.08).expected.index,5,'early reported adjacent PTS is excluded');
 const short={origin:0,pts:[0,.04]};
 assert.equal(strictSeekRecoveryTarget(short,.08,expectedVideoFrame(short,.041),0,0,0),null);
 assert.equal(strictSeekRecoveryTarget(short,.08,expectedVideoFrame(short,.041),1,null,undefined).expected.index,0);
});

class SimulatedOriginalVideo extends EventTarget{
 constructor(plan){super();this.duration=.28;this.t=0;this.readyState=4;this.seeking=false;this.callbacks=new Map();this.seq=0;this.sets=[];this.plan=plan;}
 requestVideoFrameCallback(cb){const k=++this.seq;this.callbacks.set(k,cb);return k;}
 cancelVideoFrameCallback(k){this.callbacks.delete(k);}
 get currentTime(){return this.t;}
 set currentTime(v){this.t=v;this.sets.push(v);this.readyState=1;this.seeking=true;const step=this.plan(v,this.sets.length);
  setTimeout(()=>{
   this.readyState=4;this.seeking=false;
   const callbacks=[...this.callbacks];this.callbacks.clear();
   for(const [,cb] of callbacks)cb(performance.now(),{mediaTime:step.pts,presentationTime:performance.now()});
   this.dispatchEvent(new Event('seeked'));
  },step.ms);
 }
}
test('active decoder delay past four seconds still needs an exact fresh presentation',async()=>{
 const oldRAF=globalThis.requestAnimationFrame,oldCancel=globalThis.cancelAnimationFrame;
 globalThis.requestAnimationFrame=cb=>setTimeout(()=>cb(performance.now()),0);globalThis.cancelAnimationFrame=clearTimeout;
 try{
  const timing={origin:0,pts:[0,.04,.08,.12,.16,.20,.24]};
  const v=new SimulatedOriginalVideo(()=>({pts:.12,ms:4200}));
  await seekVideo(v,.12,timing);assert.equal(v.sets.length,1);
  await seekVideo(v,.13,timing);assert.equal(v.sets.length,1,'same confirmed source interval may be reused');
 }finally{globalThis.requestAnimationFrame=oldRAF;globalThis.cancelAnimationFrame=oldCancel;}
});
test('wrong adjacent presentation cannot confirm wanted PTS or become a same-interval recovery',async()=>{
 const oldRAF=globalThis.requestAnimationFrame,oldCancel=globalThis.cancelAnimationFrame;
 globalThis.requestAnimationFrame=cb=>setTimeout(()=>cb(performance.now()),0);globalThis.cancelAnimationFrame=clearTimeout;
 try{
  const timing={origin:0,pts:[0,.04,.08,.12,.16,.20,.24]};
  const v=new SimulatedOriginalVideo((v,n)=>({pts:n===1?.16:n===2?.08:.12,ms:5}));
  await seekVideo(v,.12,timing);assert.equal(v.sets.length,3,'wrong PTS must require distinct recovery and fresh intended presentation');
  assert.ok(v.sets[1]>.08&&v.sets[1]<.12);assert.ok(v.sets[2]>.12&&v.sets[2]<.16);
 }finally{globalThis.requestAnimationFrame=oldRAF;globalThis.cancelAnimationFrame=oldCancel;}
});
test('missing exact PTS remains fail-closed and cancels pending callback',async()=>{
 const timing={origin:0,pts:[0,.04]};
 const v=new SimulatedOriginalVideo(()=>({pts:0,ms:5}));v.duration=.08;
 let cancelled=null;const cancel=v.cancelVideoFrameCallback.bind(v);
 v.cancelVideoFrameCallback=k=>{cancelled=v.callbacks.get(k);cancel(k)};
 await assert.rejects(seekVideo(v,.04,timing),/Could not confirm original video presentation at 0.040000/);
 assert.equal(v.sets.length,1,'no genuinely distinct recovery interval exists');
 assert.equal(v.callbacks.size,0);
 assert.equal(typeof cancelled,'function');
 // A callback queued before cancellation must not resurrect a failed seek.
 cancelled(performance.now(),{mediaTime:.04,presentationTime:performance.now()});
 assert.equal(v.callbacks.size,0);
});

test('strict fresh decoder recovery requires a new exact seek and discards only failed source',async()=>{
 const calls=[];let n=0;const bad=Object.assign(new Error('stalled'),{strictPresentationFailure:true});
 const result=await strictFrameWithFreshDecoder({load:async()=>{calls.push(['load',++n]);return n},seek:async e=>{calls.push(['seek',e]);if(e===1)throw bad},discard:e=>calls.push(['discard',e])});
 assert.equal(result,2);assert.deepEqual(calls,[['load',1],['seek',1],['discard',1],['load',2],['seek',2]]);
});
test('strict fresh recovery is bounded and never retries malformed or cancelled requests',async()=>{
 const bad=Object.assign(new Error('stalled'),{strictPresentationFailure:true});
 let loads=0,discards=0;
 await assert.rejects(strictFrameWithFreshDecoder({load:async()=>++loads,seek:async()=>{throw bad},discard:()=>discards++}),/Fresh original decoder could not confirm/);
 assert.equal(loads,2);assert.equal(discards,1);
 loads=0;discards=0;
 await assert.rejects(strictFrameWithFreshDecoder({load:async()=>++loads,seek:async()=>{throw Error('malformed timing')},discard:()=>discards++}),/malformed timing/);
 assert.equal(loads,1);assert.equal(discards,0);
 loads=0;let cancelled=false;
 await assert.rejects(strictFrameWithFreshDecoder({load:async()=>++loads,seek:async()=>{cancelled=true;throw bad},discard:()=>discards++,isCancelled:()=>cancelled}),/Export cancelled/);
 assert.equal(loads,1);assert.equal(discards,0);
});

test('cancellation interrupts an active strict seek before any recovery',async()=>{
 const timing={origin:0,pts:[0,.04,.08,.12]};
 const v=new SimulatedOriginalVideo(()=>({pts:.08,ms:700}));v.duration=.16;
 let cancelled=false;const start=performance.now();const timer=setTimeout(()=>{cancelled=true},30);
 try{await assert.rejects(seekVideo(v,.08,timing,()=>cancelled),/Export cancelled/);
  assert.equal(v.sets.length,1);assert.equal(v.callbacks.size,0);
  assert.ok(performance.now()-start<600,'pending decode cancellation should not wait for its deadline');
 }finally{clearTimeout(timer)}
});

class LoadFixture extends EventTarget{
 constructor(mode='load'){super();this.mode=mode;this.naturalWidth=1920;this.naturalHeight=1012;this._src='';this.currentSrc='';this.complete=false;this.removed=0;this.listeners=new Set()}
 addEventListener(name,f,opt){this.listeners.add(name);super.addEventListener(name,f,opt)}
 removeEventListener(name,f,opt){this.listeners.delete(name);super.removeEventListener(name,f,opt)}
 set src(value){
  this._src=value;if(!value)return;
  this.currentSrc=this.mode==='wrongSrc'?'blob:stale':value;
  if(this.mode==='reject'){this.dispatchEvent(new Event('error'));return}
  if(this.mode==='timeout')return;
  this.complete=true;if(this.mode==='completeOnly')return;
  if(this.mode==='wrong')this.naturalWidth=1919;
  if(this.mode==='broken')this.complete=false;
  this.dispatchEvent(new Event('load'));
 }
 get src(){return this._src}
 decode(){throw Error('A second decoder must never be used')}
 removeAttribute(k){assert.equal(k,'src');this.removed++;this._src='';this.currentSrc=''}
}
test('verified native HTMLImage has positive load and retains URL through draw',async()=>{
 const {decodeNativeOriginalImage,releaseNativeOriginalImage}=await import('../web/proxy.mjs');
 const blob=new Blob([new Uint8Array(40)],{type:'image/png'}),controller=new AbortController();
 let created=0,revoked=0;const image=new LoadFixture();
 const urls={createObjectURL(v){assert.equal(v,blob);created++;return 'blob:one'},revokeObjectURL(u){assert.equal(u,'blob:one');revoked++}};
 const loaded=await decodeNativeOriginalImage(blob,1920,1012,controller.signal,{makeImage:()=>image,urls});
 assert.equal(loaded,image);assert.ok(loaded.nativeOriginalVideo);assert.equal(loaded.src,'blob:one');assert.equal(revoked,0);assert.equal(loaded.listeners.size,0);
 try{assert.equal(loaded.src,'blob:one');throw Error('synthetic draw error')}catch(e){assert.equal(e.message,'synthetic draw error')}finally{releaseNativeOriginalImage(loaded)}
 releaseNativeOriginalImage(loaded);releaseNativeOriginalImage({});assert.equal(created,1);assert.equal(revoked,1);assert.equal(image.removed,1);assert.equal(loaded.src,'');
});
test('native HTMLImage load rejects missing positive event, error, wrong identity, dimensions and abort',async()=>{
 const {decodeNativeOriginalImage,releaseNativeOriginalImage}=await import('../web/proxy.mjs');
 const blob=new Blob([new Uint8Array(40)],{type:'image/png'});
 for(const mode of ['abort','timeout','completeOnly','reject','wrong','wrongSrc','broken']){
  const ac=new AbortController();let made=0,revoked=0;
  const image=new LoadFixture(mode==='abort'?'timeout':mode);
  const urls={createObjectURL(){made++;return 'blob:one'},revokeObjectURL(){revoked++}};
  const call=decodeNativeOriginalImage(blob,1920,1012,ac.signal,{makeImage:()=>image,urls,deadlineMs:mode==='timeout'||mode==='completeOnly'?8:1000});
  if(mode==='abort')ac.abort();
  const expected=mode==='abort'?/aborted/:mode==='timeout'||mode==='completeOnly'?/timed out/:mode==='reject'?/load failed/:mode==='wrong'?/dimensions mismatch/:/identity mismatch/;
  await assert.rejects(call,expected);
  // Late completion cannot resurrect a released lease or resolve a timed-out request.
  image.dispatchEvent(new Event('load'));await Promise.resolve();releaseNativeOriginalImage(image);
  assert.equal(image.src,'');assert.equal(made,1);assert.equal(image.removed,1);assert.equal(revoked,1);assert.equal(image.listeners.size,0);assert.equal(image.nativeOriginalVideo,undefined);
 }
 const ac=new AbortController();ac.abort();
 await assert.rejects(decodeNativeOriginalImage(blob,1920,1012,ac.signal,{makeImage(){throw Error('must not create')},urls:{}}),/aborted/);
});
