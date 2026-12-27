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
