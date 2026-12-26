// Explicit local voiceover action; no inference is triggered by editing text.
let available=false,button,dialog,active=null,opened=null,options=null;
const $=id=>document.getElementById(id);
const element=(tag,id,text)=>{const e=document.createElement(tag);if(id)e.id=id;if(text)e.textContent=text;return e};
function field(label,input){const l=document.createElement('label');l.textContent=label;l.append(input);return l}
function hint(){
 if(!opened)return;
 const fps=opened.project.fps,a=Number($('voiceoverStart').value),b=Number($('voiceoverEnd').value);
 $('voiceoverTiming').textContent=Number.isInteger(a)&&Number.isInteger(b)&&b>a?`${(a/fps).toFixed(2)}s – ${(b/fps).toFixed(2)}s (max ${((b-a)/fps).toFixed(2)}s)`:'Choose a valid frame range.';
 const text=$('voiceoverText').value,invalid=/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(text);
 $('voiceoverCount').textContent=`${Array.from(text).length}/500 characters · ${new TextEncoder().encode(text).length}/1000 bytes`+(invalid?' · Use one paragraph without line breaks.':'');
 $('voiceoverGenerate').disabled=!available||!!active||!text.trim()||text.length>1000||Array.from(text).length>500||new TextEncoder().encode(text).length>1000||invalid||!Number.isInteger(a)||!Number.isInteger(b)||a<0||b<=a||b>opened.total;
}
function setRange(mode){
 if(!opened)return;
 const {selected,project,time,total}=opened;
 const a=mode==='scene'&&selected?.track==='Scenes'?Math.round(selected.start*project.fps):Math.round(time*project.fps);
 const b=mode==='scene'&&selected?.track==='Scenes'?Math.min(total,Math.round((selected.start+selected.duration)*project.fps)):total;
 $('voiceoverStart').value=Math.max(0,Math.min(total-1,a));$('voiceoverEnd').value=b;hint();
}
function busyState(isBusy){
 for(const id of ['voiceoverText','voiceoverScope','voiceoverStart','voiceoverEnd'])$(id).disabled=isBusy||!available;
 $('voiceoverClose').disabled=isBusy;
 $('voiceoverCancel').hidden=!isBusy;$('voiceoverCancel').disabled=!isBusy;
 hint();
}
export function initVoiceoverControls(opts){
 if(button)return;options=opts;
 button=element('button','voiceoverButton','＋ Voiceover');button.type='button';button.className='small-btn';button.hidden=false;button.disabled=true;
 document.querySelector('.assets .panelhead').append(button);
 dialog=element('dialog','voiceoverDialog');const title=element('h3','', 'Generate local voiceover');
 const setup=element('p','voiceoverSetup','Available only with an installed English Piper voice. No internet, account or paid provider. Set EG_PIPER_BIN and EG_PIPER_MODEL to absolute local paths, then restart the editor.');
 const description=element('p','','Speak exactly the supplied text. The new synthetic narration is added to Voice at the chosen frame range. Existing Voice overlaps are refused; Music and SFX remain unchanged.');
 const form=element('form','voiceoverForm');form.method='dialog';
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
 dialog.append(title,setup,description,form);document.body.append(dialog);
 const style=element('style');style.textContent=`
 #voiceoverButton{font-size:10px;white-space:nowrap;padding:3px 7px}
 #voiceoverDialog{background:#22163f;color:#f2eafb;border:1px solid #77539d;border-radius:10px;width:min(470px,92vw);padding:20px;box-shadow:0 18px 80px #0008}
 #voiceoverDialog::backdrop{background:#0e0a19b8}#voiceoverDialog h3{font-size:16px;margin:0 0 8px}#voiceoverDialog p,#voiceoverDialog small{font-size:12px;color:#c6b6de;line-height:1.5}
 #voiceoverDialog label{display:flex;flex-direction:column;gap:4px;margin:8px 0;color:#dfd0f0;font-size:12px}
 #voiceoverDialog textarea,#voiceoverDialog input,#voiceoverDialog select{width:100%;border:1px solid #654c85;background:#170f2b;color:#fff;border-radius:5px;padding:7px;box-sizing:border-box}
 #voiceoverActions{display:flex;gap:7px;justify-content:flex-end;margin-top:12px}#voiceoverStatus{min-height:18px}#voiceoverStatus.error{color:#ff95b2}
 `;document.head.append(style);
 button.onclick=()=>{
  const context=options.context();if(!context.project||context.blocked)return;
  opened={...context,total:Math.floor(context.project.duration*context.project.fps+1e-6)};
  scope.options[1].disabled=opened.selected?.track!=='Scenes';scope.value=scope.options[1].disabled?'playhead':'scene';
  text.value='';status.textContent='';status.className='';
  start.max=opened.total-1;end.max=opened.total;
  setup.hidden=available;setRange(scope.value);busyState(false);dialog.showModal();
 };
 text.oninput=hint;start.oninput=hint;end.oninput=hint;
 dialog.addEventListener('cancel',e=>{if(active)e.preventDefault()});
 form.onsubmit=async e=>{
  e.preventDefault();if(active||!opened||generate.disabled)return;
  const current=options.context();
  if(current.projectId!==opened.projectId||current.project?.revision!==opened.project.revision){status.textContent='Project changed. Close and reopen this dialog.';status.className='error';return}
  const id=crypto.randomUUID().replaceAll('-','');active={id,projectId:opened.projectId};
  status.textContent='Synthesizing with local Piper…';status.className='';busyState(true);
  try{
   const result=await options.generate({request_id:id,project_id:opened.projectId,revision:opened.project.revision,text:text.value,start_frame:Number(start.value),end_frame:Number(end.value)});
   active=null;busyState(false);dialog.close();
   options.done?.(result);
  }catch(error){
   active=null;status.textContent=error.message;status.className='error';busyState(false);
  }
 };
 cancel.onclick=async()=>{
  if(!active)return;
  const job=active;cancel.disabled=true;status.textContent='Requesting cancellation…';
  try{
   const result=await options.cancel({request_id:job.id,project_id:job.projectId});
   if(active!==job)return;
   status.textContent=result.cancelled?'Cancelling local synthesis…':'Job may have already ended; wait for its result.';
   if(!result.cancelled)cancel.disabled=false;
  }catch(error){if(active===job){status.textContent=error.message;cancel.disabled=false}}
 };
}
export function setVoiceoverAvailable(value){available=value===true;if(button)button.title=available?'Generate synthetic narration from exact text with local Piper':'Configure a local English Piper model first'}
export function syncVoiceoverControls(blocked){if(button)button.disabled=!!blocked||!!active}
