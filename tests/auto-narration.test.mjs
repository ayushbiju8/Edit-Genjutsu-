import {test} from 'node:test';
import assert from 'node:assert/strict';
import {AutoNarrationCoordinator,exactSceneScripts,setAutoNarrationAvailable,takeAutoNarrationIntent,syncAutoNarrationControl} from '../web/voiceover.mjs';
const project=(revision=5)=>({revision,fps:30,duration:8,assets:[{id:'source',kind:'image'}],clips:[
 {id:'s1',track:'Scenes',start:0,duration:4,narration:'The exact reviewed claim.',text:'Fact one'},
 {id:'s2',track:'Scenes',start:4,duration:4,narration:'The second reviewed claim.',text:'Fact two'},
 {id:'g',track:'Graphics',start:0,duration:4,text:'An editable fact'}]});
function response(before){
 const clips=before.clips.filter(c=>c.track==='Scenes').map((s,i)=>({id:'voice'+i,track:'Voice',start:s.start,duration:2,text:s.narration,asset_id:'audio'+i}));
 const assets=clips.map((v,i)=>({id:v.asset_id,kind:'audio',voiceover:{engine:'piper',synthetic:true}}));
 return {result:{revision:before.revision+1,clips,assets},project:{...before,revision:before.revision+1,clips:[...before.clips,...clips],assets:[...before.assets,...assets]}};
}
function harness({narrate,exportVideo,exportAfter=true,initial=project(1)}={}){
 let current={projectId:'p',project:project(5),running:false};
 const calls=[],notes=[],cancelled=[];
 const c=new AutoNarrationCoordinator({context:()=>current,narrate:async(body,mayStart)=>{
   calls.push(['narrate',body]);if(narrate)return narrate(body,mayStart);
   const x=response(current.project);current={...current,project:x.project};return x.result;
 },exportVideo:async quality=>{calls.push(['export',quality]);return exportVideo?exportVideo():{url:'/exports/test.mp4'}},
 notice:(msg,error)=>notes.push({msg,error}),cancel:async body=>{cancelled.push(body);return {cancelled:true}},id:()=> 'f'.repeat(32)});
 const arm=()=>c.begin({projectId:'p',project:initial,seq:10,exportAfter,quality:'720p'});
 const done=()=>c.observe([{seq:11,worker:'QA',phase:'done'}]);
 const complete=(extra={})=>c.complete({projectId:'p',project:current.project,...extra});
 return {c,calls,notes,cancelled,arm,done,complete,get:()=>current,set:x=>{current=x}};
}
test('explicit one-shot local auto consent, never enabled by cloud availability',()=>{
 const box={checked:false,disabled:true};globalThis.document={getElementById:id=>id==='factAutoNarrate'?box:null};
 setAutoNarrationAvailable(false);assert.equal(box.disabled,true);
 setAutoNarrationAvailable(true);assert.equal(box.disabled,false);
 box.checked=true;assert.equal(takeAutoNarrationIntent(true),true);assert.equal(box.checked,false);assert.equal(takeAutoNarrationIntent(true),false);
 box.checked=true;assert.equal(takeAutoNarrationIntent(false),false);assert.equal(box.checked,false);
 syncAutoNarrationControl(true);assert.equal(box.disabled,true);
 delete globalThis.document;
});
test('await actual saved exact local Piper batch then export matching revision once',async()=>{
 let release;const wait=new Promise(r=>release=r);
 const h=harness({narrate:async(body,mayStart)=>{assert.equal(mayStart(),true);await wait;const x=response(h.get().project);h.set({...h.get(),project:x.project});return x.result}});
 h.arm();h.done();const finishing=h.complete();
 assert.equal(h.c.canCancelNarration,true);assert.equal(h.calls.length,1);assert.deepEqual(h.calls[0][1],{request_id:'f'.repeat(32),project_id:'p',revision:5,engine:'piper',cloud_consent:false});
 // Repeated idle observations cannot enqueue a second synthesis/export.
 assert.equal(await h.complete(),false);assert.equal(h.calls.length,1);
 release();assert.equal(await finishing,true);
 assert.deepEqual(h.calls.map(x=>x[0]),['narrate','export']);assert.equal(h.calls[1][1],'720p');assert.equal(h.c.busy,false);
});
test('narration opt-in without auto export leaves project ready for manual export',async()=>{
 const h=harness({exportAfter:false});h.arm();h.done();assert.equal(await h.complete(),true);assert.deepEqual(h.calls.map(x=>x[0]),['narrate']);
});
test('existing Voice or missing/overlapping authored scripts fail closed',async()=>{
 const initial=project(1);initial.clips.push({id:'old',track:'Voice',start:0,duration:2});
 assert.throws(()=>harness({initial}).arm(),/Existing Voice/);
 for(const mutation of [p=>delete p.clips[1].narration,p=>p.clips.push({track:'Voice',start:4,duration:1})]){
  const h=harness();h.arm();h.done();mutation(h.get().project);assert.equal(await h.complete(),false);assert.equal(h.calls.length,0);assert.equal(h.notes.at(-1).error,true);
 }
});
test('generation failure, no fresh QA, cancellation and project switch never narrate/export',async()=>{
 for(const kind of ['failed','oldqa','cancelled','switched','stale']){
  const h=harness();h.arm();if(kind!=='oldqa')h.done();else h.c.observe([{seq:10,worker:'QA',phase:'done'}]);
  if(kind==='failed')h.c.observe([{seq:12,worker:'Director',phase:'failed'}]);if(kind==='cancelled')h.c.markGenerationCancelled();
  if(kind==='stale')h.get().project.revision=1;
  assert.equal(await h.complete(kind==='switched'?{switched:true}:{}),false);assert.equal(h.calls.length,0);assert.equal(h.c.busy,false);
 }
});
test('backend refusal, missing saved voice, stale revision and wrong engine never export',async()=>{
 for(const kind of ['refusal','missing','stale','cloud']){
  const h=harness({narrate:async()=>{if(kind==='refusal')throw Error('Scene needs 5s but has 4s');
   const x=response(h.get().project);if(kind==='missing')x.project.clips.pop();if(kind==='stale')x.project.revision++;if(kind==='cloud')x.project.assets.at(-1).voiceover.engine='elevenlabs';
   h.set({...h.get(),project:x.project});return x.result;
  }});
  h.arm();h.done();assert.equal(await h.complete(),false);assert.deepEqual(h.calls.map(x=>x[0]),['narrate']);assert.match(h.notes.at(-1).msg,/manual export remains available/);
 }
});
test('cancel while narration active prevents export even if server committed first',async()=>{
 let release;const wait=new Promise(r=>release=r);
 const h=harness({narrate:async()=>{await wait;const x=response(h.get().project);h.set({...h.get(),project:x.project});return x.result}});
 h.arm();h.done();const finishing=h.complete();assert.equal(await h.c.stopNarration(),true);release();assert.equal(await finishing,false);
 assert.deepEqual(h.calls.map(x=>x[0]),['narrate']);assert.equal(h.cancelled[0].request_id,'f'.repeat(32));
});
