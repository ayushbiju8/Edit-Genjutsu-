import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chooseSource,seekTarget} from '../web/proxy.mjs';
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
