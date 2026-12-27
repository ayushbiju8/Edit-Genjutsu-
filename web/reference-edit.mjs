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
 const selection=referenceSelection(project,$('referenceAsset').value,$('referenceRaw').value,$('referencePreserveAudio').checked,$('referenceAuthorized').checked,$('referenceSoftBackdrop').checked);
 if($('referenceShortForm').checked){
  selection.reference_short_form=true;
  if($('referenceFillCrop').checked){selection.reference_fill_crop=true;delete selection.reference_soft_backdrop;if($('referenceSmartFit').checked&&!$('referenceSoftBackdrop').checked)selection.reference_smart_fit=true;}
  const hook=$('referenceHook').value.trim();
  if(hook)selection.reference_hook=hook;
 }
 return selection;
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
// The native profile carries an optional aggregate association, never a
// beat grid or the reference's cut/onset timestamps. Check the aggregate
// bounds again so malformed or legacy profiles cannot imply confidence.
export function referenceRhythmSummary(rhythm){
 const r=rhythm;
 if(!r||!Number.isSafeInteger(r.cut_count)||r.cut_count<4||!Number.isSafeInteger(r.matched_cuts)||r.matched_cuts<0||r.matched_cuts>r.cut_count||!Number.isFinite(r.chance_fraction)||r.chance_fraction<0||r.chance_fraction>1||!Number.isFinite(r.confidence)||r.confidence<0.35||r.confidence>0.85)return 'No confident cut/onset coupling measured';
 const fraction=r.matched_cuts/r.cut_count,excess=fraction-r.chance_fraction;
 if(fraction<0.75||excess<0.35||Math.abs(r.confidence-Math.min(excess,0.85))>=1e-6)return 'No confident cut/onset coupling measured';
 return r.matched_cuts+'/'+r.cut_count+' estimated cuts near audio onsets · chance coverage '+(100*r.chance_fraction).toFixed(0)+'% · evidence '+r.confidence.toFixed(2);
}
// Mirror the native unordered mix evidence gate. This describes a possible
// generation policy only; raw footage is not yet planned and a hard-cut
// instruction can override it. No reference boundary order is retained.
export function referenceTransitionMixSummary(profile={}){
 const t=profile.transitions,counts=[t?.abrupt_candidates,t?.fade_dip_candidates,t?.dissolve_candidates];
 const fallback='No qualifying mix · normal transition policy';
 if(!t||!counts.every(n=>Number.isSafeInteger(n)&&n>=0)||!Number.isFinite(t.confidence)||t.confidence<0.60||t.confidence>0.85)return fallback;
 const [abrupt,fade,dissolve]=counts,gradual=fade+dissolve,total=abrupt+gradual;
 if(!Number.isSafeInteger(total)||total<4||abrupt<2||gradual<2||total!==profile.cadence?.cut_candidates)return fallback;
 return gradual+'/'+total+' gradual (~'+Math.round(100*gradual/total)+'%) · '+abrupt+' abrupt; potential native dissolve target, subject to safe raw handles';
}
// Same-lag support is an optional reference aggregate, not a raw-shot
// assessment or a physical camera speed. Match the native evidence bounds.
export function referenceMotionSummary(profile={}){
 const m=profile.motion,limit=profile.sample_count,rate=profile.sampling_fps;
 const fallback='No reliable same-lag motion evidence';
 if(!m||!Number.isSafeInteger(limit)||limit<8||limit>720||!Number.isFinite(rate)||Math.abs(rate-8)>1e-6||
    !Number.isSafeInteger(m.total_pairs)||!Number.isSafeInteger(m.usable_pairs)||m.total_pairs<4||m.total_pairs>limit||
    m.usable_pairs<4||m.usable_pairs>m.total_pairs||m.usable_pairs/m.total_pairs<0.60||
    !Number.isFinite(m.median)||!Number.isFinite(m.p75)||m.median<0||m.median>1||m.p75<m.median||m.p75>1)return fallback;
 const mobile=m.median>=0.14&&m.p75>=0.22;
 return 'Measured '+m.usable_pairs+'/'+m.total_pairs+' reliable pairs at 8 fps · proxy median '+m.median.toFixed(2)+', p75 '+m.p75.toFixed(2)+
   (mobile?' · mobile reference evidence; raw-shot check during Generate':' · no qualifying mobile evidence');
}
// Aggregate low-saturation evidence only. The actual grade must pass a
// separate raw-shot safety check; this is not a promise to apply a filter.
export function referenceMutedLookSummary(profile={}){
 const m=profile.muted_look,n=profile.sample_count,fallback='No strong muted-color evidence';
 if(!m||!Number.isSafeInteger(n)||n<12||n>720||m.total_frames!==n||
    !Number.isSafeInteger(m.usable_frames)||m.usable_frames<12||m.usable_frames>n||m.usable_frames/n<.50||
    ![m.brightness,m.contrast,m.saturation,m.saturation_p75].every(x=>Number.isFinite(x)&&x>=0&&x<=1)||
    m.saturation_p75<m.saturation||m.saturation>.10||m.saturation_p75>.16)return fallback;
 return 'Muted reference · '+m.usable_frames+'/'+n+' usable frames · saturation median '+m.saturation.toFixed(2)+', p75 '+m.saturation_p75.toFixed(2)+' · raw-shot safety check during Generate';
}
export function styleProfileRows(profile={}){
 const pace=profile.cadence||{},look=profile.look||{},transitions=profile.transitions;
 return [
  ['Aspect',printable(profile.display_aspect??profile.aspect)],
  ['Duration',number(profile.duration_seconds,2,' s')],
  ['Pacing',number(pace.median_shot_seconds,2,' s median')+' · '+number(pace.shots_per_minute,1,' shots/min')],
  ['Cut estimates',number(pace.cut_candidates,0)+' candidates · '+printable(pace.confidence)],
  ['Transition character',transitions?number(transitions.abrupt_candidates,0)+' abrupt · '+number(transitions.fade_dip_candidates,0)+' fade/dip · '+number(transitions.dissolve_candidates,0)+' dissolve · evidence '+number(transitions.confidence):'Not measured confidently'],
  ['Transition mix',referenceTransitionMixSummary(profile)],
  ['Cut/onset coupling',referenceRhythmSummary(profile.rhythm)],
  ['Color','Brightness '+number(look.brightness)+' · Contrast '+number(look.contrast)+' · Saturation '+number(look.saturation)],
  ['Muted color',referenceMutedLookSummary(profile)],
  ['Motion','Legacy global-motion proxy '+number(look.global_motion)+' · '+number(look.motion_samples,0)+' samples (descriptive only)'],
  ['Same-lag motion',referenceMotionSummary(profile)],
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
function syncSmartFit(blocked=false){
 const smart=$('referenceSmartFit');
 const compatible=$('referenceShortForm').checked&&$('referenceFillCrop').checked&&!$('referenceSoftBackdrop').checked;
 if(!compatible)smart.checked=false;
 smart.disabled=!!blocked||busy||!active()||!compatible;
}
export function syncReferenceEdit(reset=false){
 if(!hooks)return;
 const {project,projectId,blocked}=hooks.getContext();
 const panel=$('referenceEditPanel'),ref=$('referenceAsset'),raw=$('referenceRaw');
 if(reset||projectKey!==projectId){
  projectKey=projectId;ref.value=raw.value='';$('referencePreserveAudio').checked=true;$('referenceSoftBackdrop').checked=false;$('referenceShortForm').checked=false;$('referenceFillCrop').checked=false;$('referenceFillCrop').disabled=true;$('referenceSmartFit').checked=false;$('referenceSmartFit').disabled=true;$('referenceHook').value='';$('referenceHook').disabled=true;$('referenceAuthorized').checked=false;result=null;renderProfile();
 }
 if(revisionKey!==project?.revision){revisionKey=project?.revision;result=null;renderProfile()}
 const clips=referenceCandidates(project);
 panel.hidden=!active();
 syncSmartFit(blocked);
 if(!active())return;
 updateOptions(ref,clips,raw.value);
 updateOptions(raw,clips,ref.value);
 if(result&&(result.id!==ref.value||result.raw!==raw.value)){result=null;renderProfile()}
 for(const el of [ref,raw,$('referencePreserveAudio'),$('referenceSoftBackdrop'),$('referenceShortForm'),$('referenceAuthorized'),$('referenceImport')])el.disabled=!!blocked||busy;
 $('referenceHook').disabled=!!blocked||busy||!$('referenceShortForm').checked;
 $('referenceFillCrop').disabled=!!blocked||busy||!$('referenceShortForm').checked;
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
 $('referenceSoftBackdrop').onchange=()=>{if($('referenceSoftBackdrop').checked)$('referenceFillCrop').checked=false;syncSmartFit(hooks.getContext().blocked);hooks.changed()};
 $('referenceShortForm').onchange=()=>{$('referenceHook').disabled=busy||!$('referenceShortForm').checked;$('referenceFillCrop').disabled=busy||!$('referenceShortForm').checked;if(!$('referenceShortForm').checked)$('referenceFillCrop').checked=false;syncSmartFit(hooks.getContext().blocked);hooks.changed()};
 $('referenceFillCrop').onchange=()=>{if($('referenceFillCrop').checked)$('referenceSoftBackdrop').checked=false;syncSmartFit(hooks.getContext().blocked);hooks.changed()};
 $('referenceSmartFit').onchange=()=>{syncSmartFit(hooks.getContext().blocked);hooks.changed()};
 $('referenceHook').oninput=()=>hooks.changed();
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
