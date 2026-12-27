// Reference video is analysis-only. Application generation uses only selected raw footage.
export function referenceCandidates(project){
 return (project?.assets||[]).filter(a=>a.kind==='video'&&!a.source&&!a.efhub_capture);
}
export function referenceSelection(project,referenceId,footageId,preserve=true,authorized=false,softBackdrop=false){
 const ids=new Set(referenceCandidates(project).map(a=>a.id));
 if(!ids.has(referenceId)||!ids.has(footageId)||referenceId===footageId)
  throw Error('Choose two distinct locally imported videos: a reference and raw footage.');
 if(!authorized)throw Error('Confirm you have permission to analyze the reference.');
 return {reference_asset_id:referenceId,footage_asset_id:footageId,reference_authorized:true,preserve_original_audio:!!preserve,...(softBackdrop?{reference_soft_backdrop:true}:{})};
}
const $=id=>document.getElementById(id);
let hooks, projectKey='',revisionKey=null,busy=false,result=null;
export function referenceBusy(){return busy}
const active=()=>$('provider').value==='local'&&$('localDesign').value==='reference_edit';
export function referenceEditActive(){return active()}
export function referencePayload(project){
 if(!active())return {};
 return referenceSelection(project,$('referenceAsset').value,$('referenceRaw').value,$('referencePreserveAudio').checked,$('referenceAuthorized').checked,$('referenceSoftBackdrop').checked);
}
function status(text){$('referenceStatus').textContent=text}
function updateOptions(select,clips,exclude=''){
 const selected=select.value,ids=JSON.stringify(clips.filter(a=>a.id!==exclude).map(a=>[a.id,a.name]));
 if(select.dataset.ids!==ids){
  select.dataset.ids=ids;
  select.replaceChildren(new Option('Choose a local video',''),...clips.filter(a=>a.id!==exclude).map(a=>new Option(String(a.name||'Imported video'),a.id)));
  if(clips.some(a=>a.id===selected&&a.id!==exclude))select.value=selected;
 }
}
const printable=v=>typeof v==='string'&&v.trim()?v.trim():typeof v==='number'&&Number.isFinite(v)?String(v):'Not measured';
const number=(v,n=2,suffix='')=>Number.isFinite(v)?v.toFixed(n)+suffix:'–';
export function styleProfileRows(profile={}){
 const pace=profile.cadence||{},look=profile.look||{},transitions=profile.transitions;
 return [
  ['Aspect',printable(profile.display_aspect??profile.aspect)],
  ['Duration',number(profile.duration_seconds,2,' s')],
  ['Pacing',number(pace.median_shot_seconds,2,' s median')+' · '+number(pace.shots_per_minute,1,' shots/min')],
  ['Cut estimates',number(pace.cut_candidates,0)+' candidates · '+printable(pace.confidence)],
  ['Transition character',transitions?number(transitions.abrupt_candidates,0)+' abrupt · '+number(transitions.fade_dip_candidates,0)+' fade/dip · '+number(transitions.dissolve_candidates,0)+' dissolve · evidence '+number(transitions.confidence):'Not measured confidently'],
  ['Color','Brightness '+number(look.brightness)+' · Contrast '+number(look.contrast)+' · Saturation '+number(look.saturation)],
  ['Motion','Global motion '+number(look.global_motion)+' · '+number(look.motion_samples,0)+' samples'],
  ['Sampling',number(profile.sampling_fps,1,' fps')+' · '+number(profile.sample_count,0)+' frames']
 ];
}
function renderProfile(){
 const box=$('referenceProfile');box.replaceChildren();
 box.hidden=!result;
 if(!result)return;
 for(const [name,value] of styleProfileRows(result.profile)){
  const label=document.createElement('dt'),v=document.createElement('dd');label.textContent=name;v.textContent=value;
  box.append(label,v);
 }
}
export function syncReferenceEdit(reset=false){
 if(!hooks)return;
 const {project,projectId,blocked}=hooks.getContext();
 const panel=$('referenceEditPanel'),ref=$('referenceAsset'),raw=$('referenceRaw');
 if(reset||projectKey!==projectId){
  projectKey=projectId;ref.value=raw.value='';$('referencePreserveAudio').checked=true;$('referenceSoftBackdrop').checked=false;$('referenceAuthorized').checked=false;result=null;renderProfile();
 }
 if(revisionKey!==project?.revision){revisionKey=project?.revision;result=null;renderProfile()}
 const clips=referenceCandidates(project);
 panel.hidden=!active();
 if(!active())return;
 updateOptions(ref,clips,raw.value);
 updateOptions(raw,clips,ref.value);
 if(result&&(result.id!==ref.value||result.raw!==raw.value)){result=null;renderProfile()}
 for(const el of [ref,raw,$('referencePreserveAudio'),$('referenceSoftBackdrop'),$('referenceAuthorized'),$('referenceImport')])el.disabled=!!blocked||busy;
 let ready=false;try{referenceSelection(project,ref.value,raw.value,$('referencePreserveAudio').checked,$('referenceAuthorized').checked);ready=true}catch{}
 $('referenceAnalyze').disabled=!!blocked||busy||!ready;
 if(!ready)$('run').disabled=true;
 $('referenceReady').textContent=ready?'Ready to generate':'Select both videos and confirm permission';
 if(busy){status('Analyzing reference locally…')}
 else if(!result){status(clips.length<2?'Import at least two local videos to begin.':'Analysis is optional before editing.')}
}
export function initReferenceEdit(options){
 hooks=options;
 $('referenceImport').onclick=()=>$('import').click();
 const changed=()=>{result=null;$('referenceAuthorized').checked=false;renderProfile();hooks.changed()};
 $('referenceAsset').onchange=changed;
 $('referenceRaw').onchange=changed;
 $('referenceAuthorized').onchange=()=>hooks.changed();
 $('referencePreserveAudio').onchange=()=>hooks.changed();
 $('referenceSoftBackdrop').onchange=()=>hooks.changed();
 $('referenceAnalyze').onclick=async()=>{
  const {projectId,project,blocked}=hooks.getContext(),id=$('referenceAsset').value,raw=$('referenceRaw').value,revision=project?.revision;
  if(blocked||busy)return;try{referenceSelection(project,id,raw,true,$('referenceAuthorized').checked)}catch{return}
  busy=true;hooks.changed();
  let error=null;
  try{
   const data=await hooks.api('/api/reference/analyze',{reference_asset_id:id,footage_asset_id:raw,reference_authorized:true,project_id:projectId,revision});
   if(projectId===hooks.getContext().projectId&&revision===hooks.getContext().project?.revision&&id===$('referenceAsset').value&&raw===$('referenceRaw').value){result={id,raw,profile:data.profile||data};renderProfile()}
  }catch(e){error=e.message||'Could not analyze locally';hooks.notice(error,true)}
  finally{busy=false;hooks.changed();if(error)status(error);else if(result)status('Measured estimate · not exact copying')}
 };
}
