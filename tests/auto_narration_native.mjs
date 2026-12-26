/* Optional native synthetic fixture: real local Piper batch + real headless
   Canvas export. The authored Scene edits and QA event are a controlled
   synthetic fixture, not proof of the separate public research/generator.
   Run with EG_TEST_BINARY, EG_PIPER_BIN, EG_PIPER_MODEL, EG_CHROMIUM configured. */
import assert from 'node:assert/strict';
import {spawn,execFile} from 'node:child_process';
import {promisify} from 'node:util';
import {mkdtemp,mkdir,readFile,readdir,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve,dirname} from 'node:path';
import {fileURLToPath} from 'node:url';
import {randomUUID} from 'node:crypto';
import {AutoNarrationCoordinator} from '../web/voiceover.mjs';
const run=promisify(execFile),root=resolve(dirname(fileURLToPath(import.meta.url)),'..');
const required=['EG_TEST_BINARY','EG_PIPER_BIN','EG_PIPER_MODEL','EG_CHROMIUM'];
for(const x of required)assert.ok(process.env[x],`Configure ${x}`);
const port=Number(process.env.EG_TEST_PORT||17982),base=`http://127.0.0.1:${port}`;
const temp=await mkdtemp(join(tmpdir(),'eg-auto-narration-')),data=join(temp,'data');
const out=process.env.EG_TEST_OUTPUT?resolve(process.env.EG_TEST_OUTPUT):temp;await mkdir(out,{recursive:true});
const child=spawn(resolve(process.env.EG_TEST_BINARY),[],{env:{...process.env,EG_PORT:String(port),EG_DATA:data},stdio:'ignore'});
let session,pid,latest;
const wait=ms=>new Promise(r=>setTimeout(r,ms));
const get=async path=>{const r=await fetch(base+path);assert.ok(r.ok,`${path} ${r.status}`);return r.json()};
const refresh=async()=>{const s=await get('/api/state');latest={projectId:s.project_id,project:s.project,running:s.running};pid=s.project_id;return s.project};
const post=async(path,body)=>{
 const r=await fetch(base+path,{method:'POST',headers:{'content-type':'application/json','x-eg-token':session.token,'x-eg-project':pid},body:JSON.stringify(body),signal:AbortSignal.timeout(190000)});
 const j=await r.json();if(!r.ok)throw Error(j.error||String(r.status));return j;
};
const edit=async command=>{const p=await refresh();await post('/api/edit',{revision:p.revision,command});return refresh()};
const id=()=>randomUUID().replaceAll('-','');
async function scene(start,duration,text){return edit({op:'add',clip:{id:id(),track:'Scenes',start,duration,narration:text,text:'Original fixture',style:'paper',motion:'none'}})}
try{
 for(let i=0;i<100;i++){try{session=await get('/api/session');break}catch{await wait(100)}}
 assert.equal(session?.voiceover,true);await refresh();
 const init=await edit({op:'reset',title:'Original automatic narration regression',duration:5,brief:'Synthetic local fixture'});
 let calls=[],notices=[];
 const c=new AutoNarrationCoordinator({
  context:()=>latest,
  narrate:async(body,mayStart)=>{assert.ok(mayStart());calls.push(['narrate',body]);const result=await post('/api/voiceover/scenes',body);await refresh();return result},
  exportVideo:async quality=>{
   calls.push(['export',quality,latest.project.revision]);
   const file=join(out,'auto-narrated-fixture.mp4');
   await run('python3',[join(root,'scripts/headless-export.py'),'--connect-port',String(port),'--chromium',resolve(process.env.EG_CHROMIUM),'--chromium-arg=--no-sandbox','--chromium-arg=--single-process','--quality',quality,'--output',file,'--timeout','180'],{timeout:200000,maxBuffer:1e6});
   const probe=JSON.parse((await run('ffprobe',['-v','error','-show_entries','stream=codec_type,codec_name,width,height,nb_frames,duration','-of','json',file])).stdout);
   const v=probe.streams.find(x=>x.codec_type==='video'),a=probe.streams.find(x=>x.codec_type==='audio');
   assert.equal(v.codec_name,'h264');assert.equal(v.width,720);assert.equal(v.height,1280);assert.equal(Number(v.nb_frames),150);assert.equal(a.codec_name,'aac');assert.ok(Math.abs(Number(a.duration)-5)<0.06);
   await run('ffmpeg',['-v','error','-xerror','-i',file,'-f','null','-'],{timeout:60000});
   return {url:file};
  },
  notice:(message,error)=>notices.push({message,error}),cancel:body=>post('/api/voiceover/cancel',body)
 });
 c.begin({projectId:pid,project:init,seq:100,exportAfter:true,quality:'720p'});
 await scene(0,2.5,'A clear local fact.');const before=await scene(2.5,2.5,'A second local fact.');
 c.observe([{seq:101,worker:'QA',phase:'done'}]); // controlled fixture completion
 assert.equal(await c.complete({projectId:pid,project:before}),true,JSON.stringify(notices));
 assert.deepEqual(calls.map(x=>x[0]),['narrate','export']);assert.equal(calls[1][2],before.revision+1);
 const voices=latest.project.clips.filter(x=>x.track==='Voice');assert.equal(voices.length,2);
 for(const v of voices){
  const a=latest.project.assets.find(x=>x.id===v.asset_id);assert.equal(a.voiceover.engine,'piper');assert.equal(a.voiceover.synthetic,true);
  const wav=Buffer.from(await (await fetch(base+a.url)).arrayBuffer());assert.equal(wav.subarray(0,4).toString(),'RIFF');assert.equal(wav.subarray(8,12).toString(),'WAVE');
  const w=await get(`/api/audio/${a.id}/waveform?start=0&duration=${v.duration}`);assert.ok(Math.max(...w.peaks)>0.02);
  console.log('Actual local cue:',v.text,v.start,v.duration,'WAV bytes',wav.length);
 }
 // Separate real failure fixture: script cannot fit one frame; verify no
 // asset/clip mutation and controller cannot invoke auto-export.
 const reset=await edit({op:'reset',title:'Refusal fixture',duration:5,brief:'Synthetic local fixture'});
 const fail=new AutoNarrationCoordinator({context:()=>latest,narrate:async body=>post('/api/voiceover/scenes',body),exportVideo:()=>{throw Error('unexpected export')},notice:(message,error)=>notices.push({message,error}),cancel:body=>post('/api/voiceover/cancel',body)});
 fail.begin({projectId:pid,project:reset,seq:200,exportAfter:true,quality:'720p'});
 const refusal=await scene(0,1/30,'This entire exact sentence cannot fit a single frame.');
 const files=await readdir(join(data,'media'));fail.observe([{seq:201,worker:'QA',phase:'done'}]);
 assert.equal(await fail.complete({projectId:pid,project:refusal}),false);
 assert.deepEqual(await refresh(),refusal);assert.deepEqual((await readdir(join(data,'media'))).sort(),files.sort());
 assert.match(notices.at(-1).message,/needs .* has .* no Voice clips were added/i);
 console.log('PASS actual local Piper two cues, native exact revision, headless H264/AAC 150-frame export, overlong atomic refusal and no automatic silent export');
}finally{
 child.kill('SIGTERM');await Promise.race([new Promise(r=>child.once('exit',r)),wait(4000)]);try{child.kill('SIGKILL')}catch{}
 await rm(temp,{recursive:true,force:true});
}
