// Explicit voiceover action; cloud is opt-in per job, never implicit.
let available=false,cloudAvailable=false,button,dialog,active=null,opened=null,options=null;
const $=id=>document.getElementById(id);
const element=(tag,id,text)=>{const e=document.createElement(tag);if(id)e.id=id;if(text)e.textContent=text;return e};
function field(label,input){const l=document.createElement('label');l.textContent=label;l.append(input);return l}
function chosen(){return $('voiceoverEngine')?.value||'piper'}
function ready(){return chosen()==='elevenlabs'?cloudAvailable&&$('voiceoverConsent').checked:available}
function refreshEngine(){
 const cloud=chosen()==='elevenlabs';$('voiceoverConsentWrap').hidden=!cloud;$('voiceoverConsent').checked=false;$('voiceoverSetup').hidden=cloud?cloudAvailable:available;$('voiceoverSetup').textContent=cloud?'Configure EG_ELEVENLABS_API_KEY, EG_ELEVENLABS_VOICE_ID and optional EG_ELEVENLABS_MODEL_ID on the editor host; restart. No API key in this browser.':'Set EG_PIPER_BIN and EG_PIPER_MODEL to absolute installed local paths, then restart the editor.';
 $('voiceoverGenerate').textContent=cloud?'Generate with ElevenLabs':'Generate locally';
}
function hint(){
 if(!opened)return;
 const fps=opened.project.fps,a=Number($('voiceoverStart').value),b=Number($('voiceoverEnd').value);
 $('voiceoverTiming').textContent=Number.isInteger(a)&&Number.isInteger(b)&&b>a?`${(a/fps).toFixed(2)}s – ${(b/fps).toFixed(2)}s (max ${((b-a)/fps).toFixed(2)}s)`:'Choose a valid frame range.';
 const text=$('voiceoverText').value,invalid=/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(text);
 $('voiceoverCount').textContent=`${Array.from(text).length}/500 characters · ${new TextEncoder().encode(text).length}/1000 bytes`+(invalid?' · Use one paragraph without line breaks.':'');
 $('voiceoverBatch').disabled=!ready()||!!active||!opened.scripts?.length||!!opened.batchBlocked;
 $('voiceoverGenerate').disabled=!ready()||!!active||!text.trim()||text.length>1000||Array.from(text).length>500||new TextEncoder().encode(text).length>1000||invalid||!Number.isInteger(a)||!Number.isInteger(b)||a<0||b<=a||b>opened.total;
}
function setRange(mode){
 if(!opened)return;
 const {selected,project,time,total}=opened;
 const a=mode==='scene'&&selected?.track==='Scenes'?Math.round(selected.start*project.fps):Math.round(time*project.fps);
 const b=mode==='scene'&&selected?.track==='Scenes'?Math.min(total,Math.round((selected.start+selected.duration)*project.fps)):total;
 $('voiceoverStart').value=Math.max(0,Math.min(total-1,a));$('voiceoverEnd').value=b;hint();
}
function renderScripts(){
 const scripts=opened.project.clips.filter(c=>c.track==='Scenes'&&typeof c.narration==='string'&&c.narration.trim()).sort((a,b)=>a.start-b.start);
 opened.scripts=scripts;
 const list=$('voiceoverScripts');list.replaceChildren();
 const totalChars=scripts.reduce((n,c)=>n+Array.from(c.narration).length,0),totalBytes=scripts.reduce((n,c)=>n+new TextEncoder().encode(c.narration).length,0),seconds=scripts.reduce((n,c)=>n+c.duration,0);
 const overlap=scripts.some(c=>opened.project.clips.some(v=>v.track==='Voice'&&v.start<c.start+c.duration-1e-6&&v.start+v.duration>c.start+1e-6));
 opened.batchBlocked=overlap||scripts.length>12||totalChars>2000||totalBytes>4000||seconds>60.00001;
 $('voiceoverBatchSummary').textContent=scripts.length?`${scripts.length} scripted scene${scripts.length===1?'':'s'} · ${seconds.toFixed(1)}s of ranges. Exact text, using the selected engine. Other scenes remain silent.`:'No saved scene narration scripts in this edit. Generate a themed edit, or create a single voiceover below.';
 if(overlap)$('voiceoverBatchSummary').textContent+=' Existing Voice overlaps a scripted scene; remove that clip explicitly or use a different range.';
 else if(opened.batchBlocked)$('voiceoverBatchSummary').textContent+=' Exceeds batch limits (12 scenes, 60 seconds, 2000 characters and 4000 UTF-8 bytes).';
 for(const c of scripts.slice(0,12)){
  const row=element('div');row.className='voiceover-script-row';
  row.append(element('strong','',`${c.start.toFixed(2)}s – ${(c.start+c.duration).toFixed(2)}s · ${c.text||'Scene'}`),element('p','',c.narration));list.append(row);
 }
 $('voiceoverScriptsDetails').hidden=!scripts.length;
 $('voiceoverBatch').textContent=scripts.length?`Narrate this edit (${scripts.length})`:'Narrate this edit';
}
function busyState(isBusy){
 for(const id of ['voiceoverText','voiceoverScope','voiceoverStart','voiceoverEnd'])$(id).disabled=isBusy||!(chosen()==='elevenlabs'?cloudAvailable:available);
 $('voiceoverEngine').disabled=isBusy;$('voiceoverConsent').disabled=isBusy||!cloudAvailable;
 $('voiceoverClose').disabled=isBusy;
 $('voiceoverCancel').hidden=!isBusy;$('voiceoverCancel').disabled=!isBusy;
 hint();
}
export function initVoiceoverControls(opts){
 if(button)return;options=opts;
 button=element('button','voiceoverButton','＋ Voiceover');button.type='button';button.className='small-btn';button.hidden=false;button.disabled=true;
 document.querySelector('.assets .panelhead').append(button);
 dialog=element('dialog','voiceoverDialog');const title=element('h3','', 'Generate voiceover');
 const setup=element('p','voiceoverSetup','Available only with an installed English Piper voice. No internet, account or paid provider. Set EG_PIPER_BIN and EG_PIPER_MODEL to absolute local paths, then restart the editor.');
 const engine=element('select','voiceoverEngine');engine.append(new Option('Local Piper (offline)','piper'),new Option('ElevenLabs (BYOK cloud)','elevenlabs'));engine.setAttribute('aria-label','Voiceover engine');
 const consent=element('input','voiceoverConsent');consent.type='checkbox';const consentWrap=element('label','voiceoverConsentWrap');consentWrap.append(consent,document.createTextNode(' Send exact narration text to ElevenLabs using my configured account. Credits/charges may apply even if canceled or speech does not fit.'));consentWrap.hidden=true;
 const description=element('p','','Speak exactly the supplied text. The new synthetic narration is added to Voice at the chosen frame range. Existing Voice overlaps are refused; Music and SFX remain unchanged.');
 const batchArea=element('section','voiceoverBatchArea');batchArea.append(element('h4','','Narrate a scripted edit'));
 const batchSummary=element('p','voiceoverBatchSummary','');
 const scriptsDetails=element('details','voiceoverScriptsDetails');scriptsDetails.append(element('summary','','Review exact scene scripts'),element('div','voiceoverScripts'));
 const batch=element('button','voiceoverBatch','Narrate this edit');batch.type='button';batch.className='primary';
 batchArea.append(batchSummary,scriptsDetails,batch);
 const form=element('form','voiceoverForm');form.method='dialog';
 form.append(element('h4','','Single voiceover'));
 const text=element('textarea','voiceoverText');text.rows=4;text.maxLength=500;text.placeholder='One short paragraph to speak exactly, with punctuation.';text.setAttribute('aria-label','Exact narration text');
 const count=element('small','voiceoverCount','0/500 characters');
 const scope=element('select','voiceoverScope');scope.append(new Option('Playhead to project end','playhead'),new Option('Selected scene','scene'));scope.onchange=()=>setRange(scope.value);
 const start=element('input','voiceoverStart');start.type='number';start.step='1';start.min='0';
 const end=element('input','voiceoverEnd');end.type='number';end.step='1';end.min='1';
 const timing=element('small','voiceoverTiming','');const status=element('p','voiceoverStatus','');status.setAttribute('role','status');
 const row=element('div','voiceoverActions');
 const close=element('button','voiceoverClose','Close');close.type='button';close.onclick=()=>dialog.close();
 const generate=element('button','voiceoverGenerate','Generate locally');generate.type='submit';generate.className='primary';
 const cancel=element('button','voiceoverCancel','Cancel generation');cancel.type='button';cancel.hidden=true;
 row.append(close,cancel,generate);form.append(field('Exact text',text),count,field('Range starting point',scope),field('Start frame',start),field('End frame (exclusive)',end),timing,status,row);
 dialog.append(title,field('Voiceover engine',engine),setup,consentWrap,description,batchArea,status,form);document.body.append(dialog);
 const style=element('style');style.textContent=`
 #voiceoverConsentWrap[hidden]{display:none}#voiceoverConsentWrap{display:block!important;color:#fedca2}#voiceoverConsentWrap[hidden]{display:none!important}#voiceoverDialog #voiceoverConsent{width:auto;margin-right:5px}
 #voiceoverButton{font-size:10px;white-space:nowrap;padding:3px 7px}
 #voiceoverDialog{background:#22163f;color:#f2eafb;border:1px solid #77539d;border-radius:10px;width:min(530px,92vw);max-height:88vh;overflow:auto;padding:20px;box-shadow:0 18px 80px #0008}
 #voiceoverDialog::backdrop{background:#0e0a19b8}#voiceoverDialog h3{font-size:16px;margin:0 0 8px}#voiceoverDialog p,#voiceoverDialog small{font-size:12px;color:#c6b6de;line-height:1.5}
 #voiceoverDialog label{display:flex;flex-direction:column;gap:4px;margin:8px 0;color:#dfd0f0;font-size:12px}
 #voiceoverDialog textarea,#voiceoverDialog input,#voiceoverDialog select{width:100%;border:1px solid #654c85;background:#170f2b;color:#fff;border-radius:5px;padding:7px;box-sizing:border-box}
 #voiceoverBatchArea{border:1px solid #654c85;border-radius:7px;padding:9px;margin:10px 0}#voiceoverBatchArea h4,#voiceoverForm h4{margin:0 0 6px;font-size:13px}#voiceoverScriptsDetails{margin:6px 0;font-size:12px}#voiceoverScripts{max-height:180px;overflow:auto}.voiceover-script-row{padding:5px;border-bottom:1px solid #56416c}.voiceover-script-row strong{font-size:11px}.voiceover-script-row p{margin:3px 0}#voiceoverActions{display:flex;gap:7px;justify-content:flex-end;margin-top:12px}#voiceoverStatus{min-height:18px}#voiceoverStatus.error{color:#ff95b2}
 `;document.head.append(style);
 button.onclick=()=>{
  const context=options.context();if(!context.project||context.blocked)return;
  opened={...context,total:Math.floor(context.project.duration*context.project.fps+1e-6)};
  scope.options[1].disabled=opened.selected?.track!=='Scenes';scope.value=scope.options[1].disabled?'playhead':'scene';
  text.value='';status.textContent='';status.className='';
  start.max=opened.total-1;end.max=opened.total;
  engine.value="piper";refreshEngine();renderScripts();setRange(scope.value);busyState(false);dialog.showModal();
 };
 engine.onchange=()=>{refreshEngine();busyState(false)};consent.onchange=hint;text.oninput=hint;start.oninput=hint;end.oninput=hint;
 dialog.addEventListener('cancel',e=>{if(active)e.preventDefault()});
 async function runJob(batchMode){
  if(active||!opened||(batchMode?batch.disabled:generate.disabled))return;
  const current=options.context();
  if(current.projectId!==opened.projectId||current.project?.revision!==opened.project.revision){status.textContent='Project changed. Close and reopen this dialog.';status.className='error';return}
  const id=crypto.randomUUID().replaceAll('-','');active={id,projectId:opened.projectId,cancelling:false};
  const cloud=chosen()==='elevenlabs';const job=active,body={request_id:id,project_id:opened.projectId,revision:opened.project.revision,engine:chosen(),cloud_consent:cloud&&consent.checked};
  status.textContent=batchMode?`Synthesizing ${opened.scripts.length} scenes with ${cloud?'ElevenLabs':'local Piper'}… no clips will be added until all are ready.`:`Synthesizing with ${cloud?'ElevenLabs':'local Piper'}…`;
  status.className='';busyState(true);
  let timer=null,polling=false;
  if(batchMode&&options.progress)timer=setInterval(async()=>{
   if(active!==job||job.cancelling||polling)return;polling=true;
   try{const r=await options.progress({request_id:id,project_id:job.projectId});
    if(active===job&&!job.cancelling&&r.active)status.textContent=`Synthesized ${r.completed}/${r.total} scenes. Committing only after all are ready…`;
   }catch{}finally{polling=false}
  },700);
  try{
   const result=batchMode?await options.generateBatch(body):await options.generate({...body,text:text.value,start_frame:Number(start.value),end_frame:Number(end.value)});
   active=null;busyState(false);dialog.close();options.done?.(result);
  }catch(error){
   active=null;consent.checked=false;status.textContent=error.message;status.className='error';busyState(false);
  }finally{if(timer)clearInterval(timer)}
 }
 form.onsubmit=e=>{e.preventDefault();void runJob(false)};
 batch.onclick=()=>void runJob(true);
 cancel.onclick=async()=>{
  if(!active)return;
  const job=active;job.cancelling=true;cancel.disabled=true;status.textContent='Requesting cancellation…';
  try{
   const result=await options.cancel({request_id:job.id,project_id:job.projectId});
   if(active!==job)return;
   status.textContent=result.cancelled?'Cancelling synthesis…':'Job may have already ended; wait for its result.';
   if(!result.cancelled){job.cancelling=false;cancel.disabled=false}
  }catch(error){if(active===job){job.cancelling=false;status.textContent=error.message;cancel.disabled=false}}
 };
}
export function setVoiceoverAvailable(value,cloud=false){available=value===true;cloudAvailable=cloud===true;if(button)button.title=available||cloudAvailable?'Generate synthetic narration from exact text with the explicitly selected engine':'Configure local Piper or ElevenLabs BYOK first'}
export function syncVoiceoverControls(blocked){if(button)button.disabled=!!blocked||!!active}

// One-shot explicit autonomous narration for the reviewed Fact Explainer.
// This is deliberately separate from the manual Voiceover dialog and does
// not persist cloud consent or invoke ElevenLabs. The server's existing
// batch endpoint is the authoritative atomic mutation/duration validator.
let localAutoAvailable=false;
export function setAutoNarrationAvailable(value){
 localAutoAvailable=value===true;syncAutoNarrationControl(false);
}
export function syncAutoNarrationControl(blocked){
 for(const id of ['factAutoNarrate','dataAutoNarrate','comparisonAutoNarrate']){
  const box=$(id);
  if(!box)continue;
  const reviewReady=id==='factAutoNarrate'||(id==='dataAutoNarrate'&&$('dataStoryReview')?.checked===true&&!$('dataStoryReview')?.disabled)||(id==='comparisonAutoNarrate'&&$('comparisonReview')?.checked===true&&!$('comparisonReview')?.disabled);
  box.disabled=!!blocked||!localAutoAvailable||!reviewReady;
  box.title=localAutoAvailable?'After the reviewed edit, synthesize exact scene scripts with offline Piper. If narration fails, automatic export stops.':'Configure local Piper first (EG_PIPER_BIN and EG_PIPER_MODEL). No cloud fallback.';
  if(!localAutoAvailable||!reviewReady)box.checked=false;
 }
}
export function takeAutoNarrationIntent(isFact,isData=false,isComparison=false){
 const factBox=$('factAutoNarrate'),dataBox=$('dataAutoNarrate'),comparisonBox=$('comparisonAutoNarrate');
 const wanted=(isFact&&factBox?.checked===true)||(isData&&dataBox?.checked===true)||(isComparison&&comparisonBox?.checked===true);
 // Authorization is for this generation only, and never crosses themes.
 if(factBox)factBox.checked=false;if(dataBox)dataBox.checked=false;if(comparisonBox)comparisonBox.checked=false;
 if(!wanted)return false;
 if(!localAutoAvailable)throw Error('Local Piper is not configured; automatic narration was not started.');
 return true;
}
export function exactSceneScripts(p){
 const scenes=(p?.clips||[]).filter(c=>c.track==='Scenes').sort((a,b)=>a.start-b.start);
 if(!scenes.length||scenes.some(c=>typeof c.narration!=='string'||!c.narration.trim()))
  throw Error('Every reviewed story scene needs an authored narration script. Review the edit or export manually.');
 for(const c of scenes){
  if(!Number.isFinite(c.start)||!Number.isFinite(c.duration)||c.duration<=0)throw Error('Invalid authored scene timing.');
  if((p.clips||[]).some(v=>v.track==='Voice'&&v.start<c.start+c.duration-1e-6&&v.start+v.duration>c.start+1e-6))
   throw Error('Existing Voice clips intersect the authored scenes; no narration will overwrite them.');
 }
 return scenes.map(c=>({id:c.id,text:c.narration,start:c.start,duration:c.duration}));
}
function verifyBatch(before,scripts,result,latest,projectId){
 if(latest.projectId!==projectId||!latest.project||latest.running||result?.revision!==latest.project.revision||result.revision!==before.revision+1)
  throw Error('The narrated project revision changed. No automatic export was started.');
 const p=latest.project,clips=result.clips,assets=result.assets;
 if(!Array.isArray(clips)||!Array.isArray(assets)||clips.length!==scripts.length||assets.length!==scripts.length)
  throw Error('The narration result did not contain every exact scene. No automatic export was started.');
 if(new Set(clips.map(c=>c.id)).size!==clips.length||new Set(assets.map(a=>a.id)).size!==assets.length)
  throw Error('The narration result contained duplicate assets or clips.');
 for(const s of scripts){
  const original=p.clips.find(c=>c.id===s.id&&c.track==='Scenes');
  if(!original||original.narration!==s.text||original.start!==s.start||original.duration!==s.duration)
   throw Error('An authored scene changed during narration.');
  const matching=clips.filter(v=>v.track==='Voice'&&v.text===s.text&&Math.abs(v.start-s.start)<1e-6&&v.duration>0&&v.duration<=s.duration+1e-6);
  if(matching.length!==1)throw Error('A narration cue does not fit its original scene.');
  const voice=matching[0],committed=p.clips.find(c=>c.id===voice.id),asset=p.assets.find(a=>a.id===voice.asset_id);
  if(!committed||committed.track!=='Voice'||committed.text!==voice.text||committed.asset_id!==voice.asset_id||committed.start!==voice.start||committed.duration!==voice.duration
     ||!asset||asset.kind!=='audio'||asset.voiceover?.engine!=='piper'||asset.voiceover?.synthetic!==true||!assets.some(a=>a.id===asset.id))
   throw Error('A verified local Piper Voice clip is missing from the saved timeline.');
 }
 // Original assets, other tracks, and any nonintersecting Voice remain untouched.
 if(before.assets.some(a=>!p.assets.some(b=>b.id===a.id))||before.clips.some(c=>!p.clips.some(b=>b.id===c.id)))
  throw Error('The saved narration changed existing project assets or clips unexpectedly.');
 return clips.length;
}

export class AutoNarrationCoordinator {
 constructor({context,narrate,exportVideo,notice,cancel,change=()=>{},id=()=>crypto.randomUUID().replaceAll('-','')}){
  Object.assign(this,{context,narrate,exportVideo,notice,cancel,change,id});this.job=null;
 }
 get busy(){return !!this.job}
 get awaitingGeneration(){return this.job?.phase==='generation'}
 get canCancelNarration(){return this.job?.phase==='narrating'&&!this.job.cancelled}
 begin({projectId,project,seq,exportAfter,quality}){
  if(this.job||!projectId||!project||!Number.isInteger(project.revision))throw Error('Another auto-narration workflow is active.');
  if((project.clips||[]).some(c=>c.track==='Voice'))
   throw Error('Existing Voice clips are present. Auto-narration will not replace them; remove them explicitly or leave auto-narration off.');
  this.job={projectId,revision:project.revision,seq,exportAfter:exportAfter===true,quality,phase:'generation',cancelled:false,failed:false,qaDone:false};
 }
 observe(events){
  const j=this.job;if(j?.phase!=='generation')return;
  for(const e of events||[]){if(e.seq<=j.seq)continue;if(e.phase==='failed'||e.phase==='cancelled')j.failed=true;if(e.worker==='QA'&&e.phase==='done')j.qaDone=true;}
 }
 abandon(){
  if(this.job?.phase==='generation'){this.job=null;this.change();}
 }
 markGenerationCancelled(){if(this.awaitingGeneration)this.job.cancelled=true}
 async stopNarration(){
  const j=this.job;if(j?.phase!=='narrating')return false;
  j.cancelled=true;this.change();
  // A click before the request is sent is also handled by mayStart().
  // A bounded cancellation retry closes the brief request-acceptance race.
  let accepted=false;
  for(let n=0;n<3&&this.job===j;n++){
   try{const r=await this.cancel({request_id:j.requestId,project_id:j.projectId});if(r?.cancelled){accepted=true;break}}catch{}
   if(n<2)await new Promise(r=>setTimeout(r,100));
  }
  return accepted;
 }
 async complete({projectId,project,failed=false,switched=false}){
  const j=this.job;if(j?.phase!=='generation')return false;
  try{
   if(switched||projectId!==j.projectId||!project||project.revision<=j.revision||failed||j.failed||j.cancelled||!j.qaDone)
    throw Error('Editing did not complete successfully in the original project.');
   const scripts=exactSceneScripts(project);
   j.phase='narrating';j.requestId=this.id();
   this.notice('Creating local Piper narration for the exact authored scene scripts…',false);
   this.change();
   const result=await this.narrate({request_id:j.requestId,project_id:j.projectId,revision:project.revision,engine:'piper',cloud_consent:false},()=>this.job===j&&!j.cancelled);
   if(j.cancelled)throw Error('Automatic narration was cancelled or finished before cancellation. Review saved Voice clips.');
   const count=verifyBatch(project,scripts,result,this.context(),j.projectId);
   if(j.exportAfter){
    j.phase='exporting';this.change();
    this.notice(`All ${count} local narration cues saved. Exporting the narrated revision…`,false);
    const exported=await this.exportVideo(j.quality);
    if(!exported)throw Error('Narrated export did not finish.');
   }else this.notice(`Added ${count} verified local Voice clips. Ready for manual export.`,false);
   return true;
  }catch(e){
   this.notice(`Auto-narration workflow stopped: ${e.message} Automatic export was not completed. Review the edit; manual export remains available.`,true);
   return false;
  }finally{if(this.job===j){this.job=null;this.change()}}
 }
}
