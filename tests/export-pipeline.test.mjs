import test from 'node:test';
import assert from 'node:assert/strict';
import {streamExportFrames} from '../web/export-pipeline.mjs';
const later=()=>new Promise(r=>setImmediate(r));
function deferred(){let resolve,reject;const promise=new Promise((y,n)=>{resolve=y;reject=n});return{promise,resolve,reject}}
function fixture(opts={}){
 const requests=[],events=[],gates=[];
 let cancelled=false,aborts=0;
 const run=streamExportFrames({
  frames:opts.frames??3,
  isCancelled:()=>cancelled,
  capture:async i=>{events.push('capture'+i);return opts.capture?await opts.capture(i):{i}},
  post:(i,blob)=>{assert.equal(blob.i,i);events.push('post'+i);requests.push(i);const gate=deferred();gates.push(gate);return gate.promise},
  onAck:async n=>{events.push('ack'+n)},
  abort:async()=>{aborts++;events.push('abort');if(opts.onAbort)opts.onAbort(gates)}
 });
 // Mark rejection observed from the outset, including tests that cancel.
 const settled=run.then(value=>({ok:true,value}),error=>({ok:false,error}));
 return{run:settled,events,requests,gates,cancel:()=>{cancelled=true},aborts:()=>aborts}
}
test('one outstanding frame submission overlaps next serial JPEG capture',async()=>{
 const x=fixture();
 await later();
 assert.deepEqual(x.events,['capture0','post0','capture1']);
 assert.deepEqual(x.requests,[0]);
 x.gates[0].resolve({next:1});await later();
 assert.deepEqual(x.events,['capture0','post0','capture1','ack1','post1','capture2']);
 assert.deepEqual(x.requests,[0,1]);
 x.gates[1].resolve({next:2});await later();
 assert.deepEqual(x.requests,[0,1,2]);
 let done=false;x.run.then(()=>{done=true});await later();assert.equal(done,false);
 x.gates[2].resolve({next:3});assert.equal((await x.run).ok,true);
 assert.deepEqual(x.events,['capture0','post0','capture1','ack1','post1','capture2','ack2','post2','ack3']);
 assert.equal(x.aborts(),0);
});
test('one frame waits for final ack; nothing finishes early',async()=>{
 const x=fixture({frames:1});await later();assert.deepEqual(x.events,['capture0','post0']);
 x.gates[0].resolve({next:1});assert.equal((await x.run).ok,true);assert.equal(x.aborts(),0);
});
test('wrong next index aborts and never submits prepared next JPEG',async()=>{
 const x=fixture();await later();x.gates[0].resolve({next:3});
 const r=await x.run;assert.equal(r.ok,false);assert.match(r.error.message,/acknowledgement/);
 assert.deepEqual(x.requests,[0]);assert.equal(x.aborts(),1);
});
test('failed POST while the next capture is running has no unhandled promise or next POST',async()=>{
 const wait=deferred();
 const x=fixture({capture:async i=>{if(i===1)await wait.promise;return {i}}});
 await later();x.gates[0].reject(Error('encoder pipe failed'));await later();
 assert.deepEqual(x.requests,[0]);wait.resolve();const r=await x.run;
 assert.equal(r.ok,false);assert.match(r.error.message,/encoder pipe failed/);assert.equal(x.aborts(),1);assert.deepEqual(x.requests,[0]);
});
test('render error aborts before waiting for a pending native write to settle',async()=>{
 const x=fixture({capture:async i=>{if(i===1)throw Error('presentation proof missing');return {i}},onAbort:g=>g[0].reject(Error('native aborted'))});
 const r=await x.run;assert.equal(r.ok,false);assert.match(r.error.message,/presentation proof/);assert.equal(x.aborts(),1);assert.deepEqual(x.requests,[0]);
});
test('cancellation during next strict capture discards JPEG and aborts pending frame',async()=>{
 const wait=deferred();
 const x=fixture({capture:async i=>{if(i===1)await wait.promise;return {i}},onAbort:g=>g[0].resolve({next:1})});
 await later();x.cancel();wait.resolve();const r=await x.run;
 assert.equal(r.ok,false);assert.match(r.error.message,/cancelled/);assert.equal(x.aborts(),1);assert.deepEqual(x.requests,[0]);
});
test('cancellation while waiting ACK prevents prepared blob submission',async()=>{
 const x=fixture();await later();x.cancel();x.gates[0].resolve({next:1});
 const r=await x.run;assert.equal(r.ok,false);assert.match(r.error.message,/cancelled/);assert.equal(x.aborts(),1);assert.deepEqual(x.requests,[0]);
});
test('no JPEG aborts native export without posting anything',async()=>{
 const x=fixture({capture:async ()=>null});const r=await x.run;
 assert.equal(r.ok,false);assert.match(r.error.message,/encoding failed/);assert.deepEqual(x.requests,[]);assert.equal(x.aborts(),1);
});
