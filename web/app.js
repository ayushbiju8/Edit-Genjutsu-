import {streamExportFrames} from "./export-pipeline.mjs";
import {initReferenceEdit,syncReferenceEdit,referenceEditActive,referencePayload,referenceBusy} from './reference-edit.mjs';
import {factCardStyle,drawFactCard,factCardAnchor} from './fact-card.mjs';
import {initDataStory,syncDataStory,dataStoryActive,dataStoryPayload,dataStoryBusy} from './data-story.mjs';
import {initResearchComparison,syncResearchComparison,researchComparisonActive,researchComparisonPayload,researchComparisonBusy,researchComparisonTitle} from './research-comparison.mjs';
import {initTopicResearch,syncTopicResearch,topicResearchBusy,factPackForGeneration} from "./topic-research.mjs";
import {initSkills,syncSkills,skillsPayload,skillsBusy,resetRevisionSkillsConsent} from "./skills.mjs";
import {installSportsCapture,setEfhubCaptureAvailable,efhubCaptureBusy} from "./sports-capture.mjs";
import {installSportsResearch} from "./sports-research.mjs";
import {installSports,syncSportsProject,sportsDatasetForGeneration,sportsMediaForGeneration,sportsBuildModeForGeneration} from "./sports.mjs";
import {initVoiceoverControls,setVoiceoverAvailable,syncVoiceoverControls,AutoNarrationCoordinator,setAutoNarrationAvailable,syncAutoNarrationControl,takeAutoNarrationIntent} from "./voiceover.mjs";
import {showCreativeReview} from "./creative-qa.mjs";
import {initCreativeRepair,syncCreativeRepair,creativeRepairBusy} from "./creative-repair.mjs";
import {drawDiagram,diagramAnchor,diagramPreset,installDiagramInspector,syncDiagramInspector,readDiagram,refreshDiagramLegibility} from './diagram.mjs';
import {presentationLayout,mediaGeometry,drawCinemaBackdrop,drawCinemaShape,drawCinemaHeadline,installPresentationInspector,syncPresentationInspector,readPresentation} from "./presentation.mjs";
import {drawGraphic,graphicLayers,graphicAnchor,graphicPreset,installGraphicInspector,syncGraphicInspector,readGraphic} from "./graphics.mjs";
import {CELEBRATION_STYLES,celebrationStyle,drawCelebration,celebrationAnchor,installCelebrationInspector,syncCelebrationInspector,applyCelebrationStyle} from "./celebration.mjs";
import {drawTypography,lineMotion,installTypographyInspector,syncTypographyInspector,readTypography} from "./typography.mjs";
import {transitionAt,drawSceneTransition,drawCompositeTransition,isCompositeTransition,opposingBoundaryFrame,installTransitionInspector,syncTransitionInspector,readSceneTransition} from "./transitions.mjs";
import {initVisualControls,syncVisualControls,visualInspectionBusy} from "./visual.mjs";
import {initYoutubeReference,syncYoutubeReference} from "./youtube.mjs";
import {initSources,syncSources,sourceBusy,syncSourceExport,scopedSubjectFitPayload,scopedSoundDesignPayload,scopedConciseEditPayload,conciseDurationIssue,scopedCoherentEditPayload,coherentBriefIssue,coherentDurationIssue,scopedSourceArcPayload,sourceArcBriefIssue} from "./sources.mjs";
import {initProxyControls,syncProxyControls,proxyBusy,loadVisualAsset,seekVideo,loadStrictVideoFrame,releaseVisualCache,seekTarget,expectedVideoFrame} from "./proxy.mjs";
import {initAudioControls, refreshAudioControls, audioRoles, audioCaptionMode, trackForAsset, attachWaveform, syncAudioFades, readAudioFades, audioGainAt} from "./audio.mjs";
import {drawSource,mediaLayers,fadeKeys,installMediaEffectsInspector,syncMediaEffectsInspector,readMediaEffects,reconcileCropKeyframes,clearStaleContextDetail} from "./effects.mjs";
import {TimelineNavigator,clipFrames,snapFrames,dragClipFrames} from "./timeline.mjs";
import {WorkerPresence} from "./presence.mjs";
import {LINEAR,CURVES,LIMITS,clamp,baseValue,keysFor,sampleProperty,motion,frameContains} from "./motion.mjs";
const $=id=>document.getElementById(id);
const headlessMode=location.hash==='#eg-headless';
const roles={Director:'#e6c4ff',Script:'#a994ff',Assets:'#f5bf64',Cut:'#fb668d',Captions:'#69d4fd',Motion:'#bded45',Colour:'#f58c62',Sound:'#70e5b9',QA:'#d5a1ee'};
const trackColors={Scenes:'#bda0f7',Media:'#8fd8ea',Graphics:'#efbf61',Captions:'#c0eb66',Voice:'#f59694',Music:'#96d3ad',SFX:'#d875b8'};
let token='',projectId='',project=null,running=false,seq=0,selected=null,time=0,playing=false,exporting=false,exportCancelled=false,saving=false,activeTab='Elements',widgets={},polling=false,previousRunning=false,lastFailure=false,hasSnapshot=false,drag=null,scrubbing=false,dragRaf=0;
const cache=new Map(),audioCache=new Map();let strictVideoCache=null,exportVideoTiming=null,nativeOutputFrame=null,nativeFrameAbort=null;let workerState={},previewBusy=false,previewPending=false,clockLast=0,renderSerial=0,playRaf=0,audioLast=0,displayFrame=-1,exportId=null,cancelRequest=null;
for(const [name,color] of Object.entries(roles)){const d=document.createElement('i');d.style.background=color;d.title=name;d.dataset.worker=name;$('workerDots').append(d);const row=document.createElement('div');row.className='worker';row.style.setProperty('--w',color);row.innerHTML='<i class="mark"></i><strong></strong><span class="state">IDLE</span><span class="desc">Awaiting task</span>';row.querySelector('strong').textContent=name;$('workerList').append(row);widgets[name]=row;}
// UI overlays are independent of Canvas capture: only real committed clip events
// drive presence, and off-scene targets retain a timeline pointer, not a fake preview one.
const presence=new WorkerPresence({roles,timelineLayer:$('timelineCursors'),previewLayer:$('cursorLayer'),timelineScroll:$('timelineScroll'),trackLabels:$('trackLabels'),canvas:$('canvas'),locate:id=>[...$('tracks').querySelectorAll('.clip')].find(el=>el.dataset.id===id),resolvePreview:resolvePreviewAnchor});
const timelineNav=new TimelineNavigator({scroll:$('timelineScroll'),area:$('trackArea'),labels:$('trackLabels'),ruler:$('ruler'),guide:$('snapGuide'),slider:$('timelineZoom'),zoomIn:$('timelineZoomIn'),zoomOut:$('timelineZoomOut'),fit:$('timelineFit'),readout:$('timelineZoomValue'),snapButton:$('timelineSnap'),onGeometry:()=>presence.refreshTimeline(),onManual:()=>manualFocus(),getTime:()=>time,isDragging:()=>!!drag||scrubbing});
initAudioControls(()=>project,()=>projectId);
const autoNarration=new AutoNarrationCoordinator({
 context:()=>({project,projectId,running}),
 narrate:(body,mayStart)=>generateLocalVoiceover(body,true,mayStart),
 exportVideo:quality=>doExport(quality),
 cancel:body=>api('/api/voiceover/cancel',body),
 notice:(msg,error)=>{$('status').textContent=msg;toast(msg,error)},
 change:()=>showStatus()
});
initVoiceoverControls({
 context:()=>({project,projectId,time,selected:currentClip(),blocked:running||exporting||saving||proxyBusy()||visualInspectionBusy()||sourceBusy()||creativeRepairBusy()}),
 generate:generateLocalVoiceover,generateBatch:body=>generateLocalVoiceover(body,true),
 cancel:body=>api('/api/voiceover/cancel',body),progress:body=>api('/api/voiceover/progress',body),
 done:result=>{const clip=result.clip||result.clips?.[0];if(clip){select(clip.id);setTime(clip.start)}toast(result.clips?`Added ${result.clips.length} scene narrations to Voice`:'Synthetic voiceover added to Voice')}
});
initProxyControls(api,()=>{renderSerial++;lastPreviewKey='';showStatus();requestPreview()},toast);
initVisualControls(api,showStatus,toast);
initSources({api,getContext:()=>({project,projectId,targetDuration:Number($('duration').value),hasSelectedAudio:()=>!!project&&Object.values(audioRoles(project)).some(role=>role!=='ignore'),planner:$('provider').value,scopedVideoCompatible:!['highlights','reference_edit','data_story','research_comparison','fact_explainer','sports'].includes($('localDesign').value),blocked:running||exporting||saving||proxyBusy()||visualInspectionBusy()}),changed:()=>showStatus(),refresh:async()=>{while(polling)await new Promise(r=>setTimeout(r,10));const s=await api('/api/state');acceptProjectSnapshot(s,true);processEvents(s.events);activeTab='Media';document.querySelector('[data-tab=Media]').click();showStatus();},generate:async (topic,ids,subjectFit=false,soundDesign=false,conciseEdit=false,coherentEdit=false,sourceArc=false)=>{$('brief').value=topic;await runGeneration(ids,subjectFit,soundDesign,conciseEdit,coherentEdit,sourceArc);}});
initYoutubeReference({api,getContext:()=>({project,projectId,blocked:running||exporting||saving||proxyBusy()||sourceBusy()||visualInspectionBusy()})});
initCreativeRepair({api,getContext:()=>({project,projectId,blocked:running||exporting||saving||proxyBusy()||sourceBusy()||visualInspectionBusy()}),changed:()=>showStatus(),refresh:async result=>{
 while(polling)await new Promise(r=>setTimeout(r,10));const s=await api('/api/state');acceptProjectSnapshot(s,true);processEvents(s.events);showStatus();
 if(projectId===result.project_id&&project?.revision===result.revision){const c=project.clips.find(c=>c.id===result.clip_id);if(c){setPlaying(false);select(c.id);setTime(c.start)}}
},notice:msg=>toast(msg)});

initSkills({api,getContext:()=>({projectId,blocked:running||exporting||saving||proxyBusy()||visualInspectionBusy()||sourceBusy()||creativeRepairBusy()||efhubCaptureBusy()}),changed:()=>showStatus()});

initReferenceEdit({api,getContext:()=>({project,projectId,blocked:running||exporting||saving||proxyBusy()||visualInspectionBusy()||sourceBusy()||creativeRepairBusy()||efhubCaptureBusy()||skillsBusy()||topicResearchBusy()}),changed:()=>showStatus(),notice:toast});
initTopicResearch({api,getContext:()=>({project,projectId,blocked:running||exporting||saving||proxyBusy()||visualInspectionBusy()||sourceBusy()||creativeRepairBusy()||efhubCaptureBusy()||skillsBusy()}),changed:()=>showStatus(),refresh:async()=>{while(polling)await new Promise(r=>setTimeout(r,10));const s=await api('/api/state');acceptProjectSnapshot(s,true);processEvents(s.events);showStatus();},notice:msg=>toast(msg),generate:async(label,packId,visualIds)=>{$('brief').value=label;await runGeneration(visualIds||null);}});
initDataStory({getContext:()=>({project,projectId,blocked:running||exporting||saving||proxyBusy()||visualInspectionBusy()||sourceBusy()||creativeRepairBusy()||efhubCaptureBusy()||skillsBusy()||topicResearchBusy()||referenceBusy()||researchComparisonBusy()||autoNarration.busy}),changed:()=>showStatus(),generate:async(title)=>{$('brief').value=title;await runGeneration();}});
initResearchComparison({api,getContext:()=>({project,projectId,blocked:running||exporting||saving||proxyBusy()||visualInspectionBusy()||sourceBusy()||creativeRepairBusy()||efhubCaptureBusy()||skillsBusy()||topicResearchBusy()||referenceBusy()||dataStoryBusy()||autoNarration.busy}),changed:()=>showStatus(),generate:async(title)=>{$('brief').value=title;await runGeneration();}});

function setFollow(enabled){const b=$('followWorkers');b.setAttribute('aria-pressed',String(enabled));b.title=enabled?'Follow real worker edits in the composition':'Stay at your current playhead';}
const followEnabled=()=>$('followWorkers').getAttribute('aria-pressed')==='true';
function manualFocus(){if(running||presence.workers.size)setFollow(false)}
$('followWorkers').onclick=()=>setFollow(!followEnabled());
function toast(msg,error=false){const t=$('toast');t.textContent=msg;t.classList.add('open');t.classList.toggle('error',error);clearTimeout(toast.timer);toast.timer=setTimeout(()=>t.classList.remove('open'),4000)}
async function api(url,body=null,method=body===null?'GET':'POST',type='application/json'){const headers={};if(method!=='GET'||url==='/api/skills'){headers['x-eg-token']=token;if(projectId)headers['x-eg-project']=projectId;}let payload=body;if(body!==null&&type==='application/json'){headers['content-type']=type;payload=JSON.stringify(body)}else if(body!==null&&type)headers['content-type']=type;const r=await fetch(url,{method,headers,body:payload});let j;try{j=await r.json()}catch{j={error:r.statusText}}if(!r.ok)throw Error(j.error||r.statusText);return j}
const fmt=t=>`${String(Math.floor(t/60)).padStart(2,'0')}:${String(Math.floor(t%60)).padStart(2,'0')}.${String(Math.floor((t%1)*100)).padStart(2,'0')}`;
const framesnap=x=>Math.round(x*project.fps)/project.fps;
const framecode=(t,fps)=>{const f=Math.max(0,Math.floor(t*fps+1e-6));return [Math.floor(f/(fps*60)),Math.floor(f/fps)%60,f%fps].map(n=>String(n).padStart(2,'0')).join(':')};
function setTime(t,syncKey=true){if(!project)return;time=clamp(playing?t:framesnap(t),0,Math.max(0,project.duration-1/project.fps));const frame=Math.floor(time*project.fps+1e-6);if(frame!==displayFrame||!playing){displayFrame=frame;$('timecode').textContent=framecode(time,project.fps);$('previewTime').textContent=framecode(time,project.fps)+" / "+framecode(project.duration,project.fps);$('scrub').value=time;$('playhead').style.left=`${100*time/project.duration}%`;if(!playing&&selected){if(syncKey)syncKeyInspector();refreshDiagramLegibility(time,project.fps);}presence.requestedFrame(project,time);if(playing||(running&&followEnabled()))timelineNav.reveal(time);if(!exporting)requestPreview();}}
function setPlaying(next){if(playing===next)return;playing=next;clockLast=performance.now();$('play').textContent=$('previewPlay').textContent=playing?'Ⅱ':'▶︎';if(playing){manualFocus();audioLast=0;playRaf=requestAnimationFrame(tick)}else{cancelAnimationFrame(playRaf);for(const e of audioCache.values())e.pause();}}
function showStatus(){const proxy=proxyBusy(),inspection=visualInspectionBusy(),sourcing=sourceBusy(),heavy=proxy||inspection||sourcing||creativeRepairBusy()||efhubCaptureBusy()||skillsBusy()||topicResearchBusy()||referenceBusy()||dataStoryBusy()||researchComparisonBusy();syncVoiceoverControls(!project||running||exporting||saving||heavy);const n=(running||exporting)?Object.entries(workerState).filter(([name,phase])=>Object.hasOwn(roles,name)&&['editing','planning','committed','validating','rendering'].includes(phase)).length:0;$('workCount').textContent=`${n} / 9`;$('run').disabled=running||exporting||saving||heavy;$('refine').disabled=running||exporting||saving||heavy||!project?.clips.length;$('stop').disabled=!running&&!autoNarration.canCancelNarration;$('export').disabled=$('exportQuality').disabled=$('originalDecoder').disabled=running||exporting||saving||heavy;$('undo').disabled=$('redo').disabled=running||exporting||saving||heavy;$('newProject').disabled=$('projectPicker').disabled=running||exporting||saving||heavy;if(project)refreshAudioControls(project,running||exporting||saving);$('import').disabled=running||exporting||saving||heavy;syncProxyControls(project,projectId,running||exporting||saving||inspection||sourcing);syncVisualControls(project,projectId,running||exporting||saving||proxy||sourcing);syncSources();syncYoutubeReference();syncCreativeRepair();syncFootagePicker();syncSkills();syncTopicResearch();syncReferenceEdit();syncDataStory();syncResearchComparison();syncHighlightsPortrait(false,running||exporting||saving||heavy);syncAutoNarrationControl(!project||running||exporting||saving||heavy);}
function processEvents(events){
 let followTarget=null;
 for(const e of events.filter(e=>e.seq>seq)){
  seq=e.seq;const w=widgets[e.worker],c=roles[e.worker]||'#fff';if(w)workerState[e.worker]=e.phase;
  if(w){const activePhase=['editing','planning','committed','validating','rendering'].includes(e.phase);w.classList.toggle('active',activePhase);w.classList.toggle('done',e.phase==='done');w.querySelector('.state').textContent=e.phase==='committed'?'EDIT':e.phase.toUpperCase();w.querySelector('.desc').textContent=e.message;const dot=$('workerDots').querySelector(`[data-worker="${e.worker}"]`);dot?.classList.toggle('active',activePhase);dot?.classList.toggle('done',e.phase==='done')}
  const line=document.createElement('div');line.dataset.seq=e.seq;const name=document.createElement('b');name.style.setProperty('--w',c);name.textContent=e.worker+' ';line.append(name,document.createTextNode(e.message));$('eventLog').append(line);if($('eventLog').children.length>120)$('eventLog').firstChild.remove();$('eventLog').scrollTop=$('eventLog').scrollHeight;$('status').textContent=e.message;if(e.phase==='failed')lastFailure=true;if(!headlessMode&&e.phase==='export_requested'&&hasSnapshot&&!running&&!exporting&&!autoNarration.busy)void doExport('1080p');
  // The initial snapshot may contain historical commits; log them without replaying.
  if(hasSnapshot&&e.phase==='committed'&&roles[e.worker]&&e.target){
   const clip=project?.clips.find(x=>x.id===e.target);
   if(clip){presence.accept(e);if(running&&!playing&&!exporting&&followEnabled()&&visual(clip))followTarget=clip}
  }
 }
 // Follow at most one actual visual commit per server batch. Timeline presence
 // still queues the other workers independently, so concurrent edits stay visible.
 if(followTarget)setTime(followTarget.start+Math.min(.65,followTarget.duration/2));
 showStatus();
}
// Workspace picker keeps its own identity separate from a generated title.
async function refreshProjectPicker(){
 try{const list=await api('/api/projects');if(list.active!==projectId)return;const picker=$('projectPicker');picker.replaceChildren();for(const item of list.projects){const o=document.createElement('option');o.value=item.id;o.textContent=item.label;picker.append(o)}picker.value=projectId;}catch(e){toast('Project list unavailable: '+e.message,true)}
}
function resetProjectView(){
 setPlaying(false);selected=null;time=0;displayFrame=-1;drag=null;seq=0;workerState={};lastFailure=false;hasSnapshot=false;lastPreviewKey='';setFollow(true);
 $('eventLog').innerHTML='';$('status').textContent='Project opened';$('resultLink').hidden=true;syncSourceExport();showCreativeReview(null);$('exportBox').hidden=true;
 for(const row of Object.values(widgets)){row.classList.remove('done','active');row.querySelector('.state').textContent='IDLE';row.querySelector('.desc').textContent='Awaiting task'}
 presence.reset();timelineNav.reset();scrubbing=false;cancelAnimationFrame(dragRaf);dragRaf=0;for(const d of $('workerDots').children)d.classList.remove('active','done');
 for(const media of [...cache.values(),...audioCache.values()]){if(media instanceof HTMLMediaElement){media.pause();media.removeAttribute('src');media.load();}}
 cache.clear();audioCache.clear();
}
function syncFootagePicker(reset=false){
 const picker=$('footagePicker'),row=$('footagePickerRow'),design=$('localDesign').value;
 const allowed=$('provider').value==='local'&&['classic','highlights'].includes(design);
 const videos=(project?.assets||[]).filter(a=>a.kind==='video'&&!a.source&&!a.efhub_capture);
 const ids=JSON.stringify(videos.map(a=>a.id));
 if(picker.dataset.sourceIds!==ids){
  const prev=picker.value;picker.dataset.sourceIds=ids;
  picker.replaceChildren(new Option('Auto · single imported video',''),...videos.map(a=>new Option(a.name,a.id)));
  if(videos.some(a=>a.id===prev))picker.value=prev;
 }
 if(reset||!allowed)picker.value='';
 row.hidden=!allowed||(!videos.length&&design!=='highlights');
 picker.disabled=!allowed||running||exporting||saving;
}
// Portrait Highlights is deliberately a per-project/per-mode UI opt-in.
// Classic auto-footage editing and every other planner retain their defaults.
function syncHighlightsPortrait(reset=false,blocked=running||exporting||saving){
 const control=$('highlightsPortrait'),row=$('highlightsPortraitRow');
 const available=!!project&&$('provider').value==='local'&&$('localDesign').value==='highlights';
 if(reset||!available)control.checked=false;
 row.hidden=!available;
 control.disabled=!available||blocked;
}
function highlightsPortraitPayload(provider,design,requested=false,visualAssetIds=null){
 return provider==='local'&&design==='highlights'&&requested===true&&visualAssetIds===null?{highlights_portrait:true}:{};
}
function acceptProjectSnapshot(s,force=false){
 const switched=!!projectId&&projectId!==s.project_id, first=!projectId;
 if(switched||s.reset)resetProjectView();
 projectId=s.project_id||projectId;syncSkills();
 if(s.project&&(force||switched||s.reset||!project||s.project.revision!==project.revision)){
   project=s.project;$('projectTitle').textContent=project.title;$('revision').textContent=`r${project.revision} · Saved locally`;
   $('scrub').max=Math.max(0,project.duration-1/project.fps);$('scrub').step=1/project.fps;time=clamp(time,0,Math.max(0,project.duration-1/project.fps));
   if(switched||first){if(switched||project.brief)$('brief').value=project.brief||'';const duration=$('duration'),v=String(project.duration);if(![...duration.options].some(o=>o.value===v))duration.add(new Option(project.duration+' sec',v));duration.value=v;}
   syncSportsProject(project,projectId);syncTopicResearch();
   syncFootagePicker(switched||first||s.reset);
   syncHighlightsPortrait(switched||first||s.reset);
   assetGrid();timeline();syncInspector();setTime(time);requestPreview();
 }
 if(switched||first||s.reset)void refreshProjectPicker();
 return switched||s.reset;
}
$('projectPicker').onchange=async()=>{const id=$('projectPicker').value;setPlaying(false);if(!await saveChange('/api/projects/open',{id}))$('projectPicker').value=projectId;};
$('newProject').onclick=()=>{$('newProjectName').value='';$('projectDialog').showModal();$('newProjectName').focus()};
$('projectDialogForm').onsubmit=async e=>{e.preventDefault();if(e.submitter?.value==='cancel'){$('projectDialog').close();return}const label=$('newProjectName').value.trim();if(!label)return;setPlaying(false);if(await saveChange('/api/projects',{label}))$('projectDialog').close()};
let pollTimer=null;
async function poll(){if(saving){clearTimeout(pollTimer);pollTimer=setTimeout(poll,150);return}if(polling)return;clearTimeout(pollTimer);polling=true;try{
 const s=await api(project?`/api/state?since=${seq}&revision=${project.revision}&project_id=${encodeURIComponent(projectId)}`:'/api/state');
 previousRunning=running;running=s.running;const switched=acceptProjectSnapshot(s);autoNarration.observe(s.events);processEvents(s.events);hasSnapshot=true;
 if(previousRunning&&!running)syncInspector();
 if(!headlessMode&&previousRunning&&!running&&autoNarration.awaitingGeneration){
  // Consume the one-shot request before ordinary auto-export can fire.
  // generateLocalVoiceover sets saving synchronously then waits for this poll.
  void autoNarration.complete({projectId,project,failed:lastFailure,switched});
 }else if(!headlessMode&&!switched&&previousRunning&&!running&&!lastFailure&&!autoNarration.busy&&$('autoExport').checked&&!exporting&&project.clips.length){void doExport($('exportQuality').value)}
 showStatus();
 }catch(e){$('status').textContent='Disconnected from local service'}finally{polling=false;pollTimer=setTimeout(poll,running?130:650)}}
function updateClipDrag(clientX){
 if(!drag)return;const d=drag;d.lastX=clientX;
 if(project.revision!==d.revision){stopClipDrag();timeline();return}
 const deltaPx=timelineNav.worldX(clientX)-d.startWorld;
 d.moved=d.moved||Math.abs(deltaPx)>3;
 const value=dragClipFrames({start:d.startFrame,end:d.endFrame,delta:deltaPx/timelineNav.pixelsPerFrame,edge:d.edge,total:timelineNav.total,points:d.points,threshold:timelineNav.magnetic?8/timelineNav.pixelsPerFrame:0});
 d.value=value;d.el.style.left=`${100*value.start/timelineNav.total}%`;d.el.style.width=`${100*(value.end-value.start)/timelineNav.total}%`;timelineNav.showGuide(d.moved?value.snap:null);
}
function dragScrollTick(){
 dragRaf=0;if(!drag)return;
 if(timelineNav.dragScroll(drag.lastX)){updateClipDrag(drag.lastX);if(drag)dragRaf=requestAnimationFrame(dragScrollTick)}
}
function stopClipDrag(){
 const d=drag;drag=null;cancelAnimationFrame(dragRaf);dragRaf=0;timelineNav.hideGuide();return d;
}
function timeline(){
 if(drag)stopClipDrag();
 let tracks=$('tracks'),labels=$('trackLabels');tracks.innerHTML=labels.innerHTML='';
 for(const [name,color]of Object.entries(trackColors)){
  let l=document.createElement('div');l.className='track-label';l.style.setProperty('--track',color);l.textContent=name;labels.append(l);
  let row=document.createElement('div');row.className='track';row.dataset.track=name;row.style.setProperty('--track',color);tracks.append(row);
  for(const c of project.clips.filter(x=>x.track===name)){
   const el=document.createElement('div');el.className='clip';el.dataset.id=c.id;el.style.left=`${c.start/project.duration*100}%`;el.style.width=`${c.duration/project.duration*100}%`;el.title=`${name} · ${framecode(c.start,project.fps)} · ${c.duration.toFixed(2)}s`;
   const label=document.createElement('span');label.className='clip-label';label.textContent=c.text||project.assets.find(a=>a.id===c.asset_id)?.name||c.style;el.append(label);attachWaveform(el,c,api);
   for(const side of ['left','right']){const h=document.createElement('i');h.className='trim-edge '+side;h.dataset.edge=side;h.title='Drag to trim '+side;el.append(h)}
   const grouped=new Map();for(const k of c.keyframes||[]){if(!grouped.has(k.frame))grouped.set(k.frame,[]);grouped.get(k.frame).push(k.property)}
   for(const [frame,props] of grouped){const dot=document.createElement('i');dot.className='key-dot';dot.style.left=`${100*frame/(c.duration*project.fps)}%`;dot.dataset.frame=frame;dot.title=`Frame ${frame}: ${props.join(', ')}`;dot.addEventListener('pointerdown',e=>{e.stopPropagation();select(c.id);if(!props.includes($('kfProperty').value))$('kfProperty').value=props[0];moveToKey(frame)});el.append(dot)}
   el.classList.toggle('selected',selected===c.id);row.append(el);
   el.addEventListener('pointerdown',e=>{
      if(e.button!==0)return;e.stopPropagation();manualFocus();select(c.id);if(running||exporting||saving)return;
      setPlaying(false);const {start,end}=clipFrames(c,project.fps);
      drag={id:c.id,edge:e.target.dataset.edge||'',startWorld:timelineNav.worldX(e.clientX),startFrame:start,endFrame:end,clip:c,el,revision:project.revision,points:snapFrames(project,c.id,time),lastX:e.clientX,moved:false,value:null};el.setPointerCapture(e.pointerId);
   });
   el.addEventListener('pointermove',e=>{
      if(drag?.id!==c.id)return;updateClipDrag(e.clientX);if(drag&&!dragRaf)dragRaf=requestAnimationFrame(dragScrollTick);
   });
   el.addEventListener('pointerup',async e=>{
      if(drag?.id!==c.id)return;const d=stopClipDrag(),v=d.value;
      if(d.moved&&v){
        if(v.start!==d.startFrame||v.end!==d.endFrame){
          const start=v.start/project.fps,end=v.end/project.fps;
          const ok=d.edge?await edit({op:'trim',id:c.id,start,end},d.revision):await edit({op:'update',clip:{...d.clip,start}},d.revision);
          if(!ok)timeline();
        }else timeline();
      }else setTime(c.start+Math.min(c.duration/2,.4));
   });
   for(const name of ['pointercancel','lostpointercapture'])el.addEventListener(name,()=>{if(drag?.id===c.id){stopClipDrag();timeline()}});
  }
 }timelineNav.configure(project);$('timelineFps').textContent=project.fps+' FPS';presence.updateProject(project);setTime(time)
}
let curveDraft=[...LINEAR],curveDrag=null;
const visual=c=>c&&['Scenes','Media','Graphics','Captions'].includes(c.track);
function currentClip(){return project?.clips.find(x=>x.id===selected)}
function select(id){if(saving)return;selected=id;for(const x of document.querySelectorAll('.clip'))x.classList.toggle('selected',x.dataset.id===id);syncInspector()}
function syncInspector(){const c=currentClip();syncCelebrationInspector(c,!c||running||exporting||saving);syncGraphicInspector(c,!c||running||exporting||saving,project);syncDiagramInspector(c,!c||running||exporting||saving,time,project?.fps||30);const sceneAt=project?.clips.filter(x=>x.track==='Scenes'&&frameContains(x,c?.start??0)).at(-1);const inspectorSpec=presentationLayout(sceneAt,layouts[sceneAt?.layout]||layouts.editorial);syncPresentationInspector(c,!c||running||exporting||saving);syncTypographyInspector(c?.graphic||c?.diagram||celebrationStyle(c)||(c?.track==='Scenes'&&c.presentation==='clean')?null:c,!c||running||exporting||saving,inspectorSpec);syncTransitionInspector(c,!c||running||exporting||saving,project);syncAudioFades(c,!c||running||exporting||saving);syncMediaEffectsInspector(c,!c||running||exporting||saving,project);$('selectionName').textContent=c?.track||'No selection';for(const id of ['apply','remove','split'])$(id).disabled=!c||running||exporting||saving;
 for(const id of ['clipText','clipStart','clipDuration','clipScale','clipColor','clipMotion','clipLayout','clipTheme','clipAsset','clipSource','clipVolume'])$(id).disabled=!c||running||exporting||saving;
 const isScene=c?.track==='Scenes',isMedia=c?.track==='Media',isAudio=['Voice','Music','SFX'].includes(c?.track);
 for(const [id,hide] of [['layoutField',!isScene],['themeField',!isScene],['assetField',!isMedia&&!isAudio],['volumeField',!isAudio]])$(id).hidden=hide;
 $('sourceField').hidden=!(isAudio||(isMedia&&c.asset_id&&project.assets.find(a=>a.id===c.asset_id)?.kind==='video'));
 if(c){for(const [id,value]of Object.entries({clipText:c.text,clipStart:c.start,clipDuration:c.duration,clipScale:c.scale,clipColor:c.color||'#bdec55',clipMotion:c.motion||'none',clipLayout:c.layout||'editorial',clipTheme:c.style==='ink'?'ink':'paper',clipSource:c.source_in||0,clipVolume:c.volume??1})){$(id).value=value}
 const select=$('clipAsset');select.replaceChildren();if(isMedia||isAudio){const options=isMedia?[['','Automatic / graphic'],...['orbit','steps','rings','cards','spark'].map(x=>['shape:'+x,x+' graphic'])]:[['','No audio']];for(const a of project.assets.filter(a=>isAudio?a.kind==='audio':a.kind==='image'||a.kind==='video'))options.push(['asset:'+a.id,a.name]);for(const [v,label] of options){const o=document.createElement('option');o.value=v;o.textContent=label;select.append(o)}select.value=c.asset_id?'asset:'+c.asset_id:isMedia&&['orbit','steps','rings','cards','spark'].includes(c.style)?'shape:'+c.style:''}
 for(const id of ['clipStart','clipDuration','clipSource'])$(id).step=1/project.fps}syncKeyInspector()}
function drawCurve(){
 const p=[22+curveDraft[0]*171,105-curveDraft[1]*97,22+curveDraft[2]*171,105-curveDraft[3]*97];
 $('curvePath').setAttribute('d',`M22 105 C${p[0]} ${p[1]} ${p[2]} ${p[3]} 193 8`);
 $('curveHandles').setAttribute('d',`M22 105 L${p[0]} ${p[1]} M193 8 L${p[2]} ${p[3]}`);
 for(const [id,x,y] of [['curveH1',p[0],p[1]],['curveH2',p[2],p[3]]]){const el=$(id);el.setAttribute('cx',x);el.setAttribute('cy',y);el.classList.toggle('disabled',!visual(currentClip())||running||exporting||saving)}
 const match=Object.keys(CURVES).find(k=>CURVES[k].every((v,i)=>Math.abs(v-curveDraft[i])<1e-5));$('kfEasing').value=match||'custom'
}
function syncKeyInspector(explicitFrame=null){
 const clip=currentClip(),enabled=visual(clip)&&!running&&!exporting&&!saving,prop=$('kfProperty').value;
 for(const id of ['kfProperty','kfFrame','kfValue','kfEasing','kfSet','kfRemove','kfPrev','kfNext'])$(id).disabled=!enabled;
 $('keyList').innerHTML='';$('keyCount').textContent=String(clip?.keyframes?.length||0);
 if(!visual(clip)){curveDraft=[...LINEAR];$('curveHint').textContent='Choose a visual clip to edit easing';drawCurve();return}
 const count=Math.floor(clip.duration*project.fps+1e-6);const frame=clamp(explicitFrame??Math.round((time-clip.start)*project.fps),0,count);
 $('kfFrame').max=count;$('kfFrame').value=frame;
 const [min,max,step]=LIMITS[prop];$('kfValue').min=min;$('kfValue').max=max;$('kfValue').step=step;$('kfValue').value=Number(sampleProperty(clip,prop,frame).toFixed(3));
 const ks=keysFor(clip,prop),exact=ks.find(k=>k.frame===frame),prev=ks.filter(k=>k.frame<=frame).at(-1);
 curveDraft=[...(exact?.curve||prev?.curve||LINEAR)];drawCurve();
 $('curveHint').textContent=exact?'Outgoing curve from this key':'Set a key at frame '+frame;
 $('kfRemove').disabled=!enabled||!exact;$('kfPrev').disabled=!enabled||!ks.some(k=>k.frame<frame);$('kfNext').disabled=!enabled||!ks.some(k=>k.frame>frame);
 if(!ks.length){const msg=document.createElement('span');msg.className='muted';msg.textContent='No keys on this property';$('keyList').append(msg)}
 for(const k of ks){const b=document.createElement('button');b.textContent=`◆ ${k.frame} · ${Number(k.value.toFixed(2))}`;b.classList.toggle('is-key',k.frame===frame);b.disabled=!enabled;b.onclick=()=>moveToKey(k.frame);$('keyList').append(b)}
}
function moveToKey(frame){const c=currentClip();if(!visual(c))return;frame=clamp(Math.round(frame),0,Math.floor(c.duration*project.fps+1e-6));setPlaying(false);setTime(c.start+frame/project.fps,false);syncKeyInspector(frame)}
async function setKeyframe(){const c=currentClip();if(!visual(c)||running||exporting||saving)return;const prop=$('kfProperty').value,frame=Number($('kfFrame').value),value=Number($('kfValue').value);if((c.effects?.active_picture||c.effects?.foreground_panel)&&prop==='crop_zoom')return toast('Turn off the measured aperture before adding crop magnification keys',true);if(!Number.isInteger(frame)||!Number.isFinite(value))return toast('Enter a valid frame and value',true);const keys=(c.keyframes||[]).filter(k=>k.property!==prop||k.frame!==frame);keys.push({property:prop,frame,value,curve:[...curveDraft]});keys.sort((a,b)=>a.frame-b.frame||a.property.localeCompare(b.property));const next=clearStaleContextDetail(c,{...c,keyframes:keys},project.assets.find(a=>a.id===c.asset_id));if(await edit({op:'update',clip:next}))moveToKey(frame)}
$('kfProperty').onchange=()=>syncKeyInspector(Number($('kfFrame').value));$('kfFrame').onchange=()=>moveToKey(Number($('kfFrame').value));$('kfEasing').onchange=()=>{if(CURVES[$('kfEasing').value]){curveDraft=[...CURVES[$('kfEasing').value]];drawCurve();$('curveHint').textContent='Draft curve · set key to save'}};
$('kfSet').onclick=setKeyframe;
$('kfRemove').onclick=async()=>{const c=currentClip();if(!visual(c))return;const frame=Number($('kfFrame').value),prop=$('kfProperty').value;if(await edit({op:'update',clip:{...c,keyframes:(c.keyframes||[]).filter(k=>k.property!==prop||k.frame!==frame)}}))moveToKey(frame)};
$('kfPrev').onclick=()=>{const c=currentClip();if(c){const k=keysFor(c,$('kfProperty').value).filter(k=>k.frame<Number($('kfFrame').value)).at(-1);if(k)moveToKey(k.frame)}};
$('kfNext').onclick=()=>{const c=currentClip();if(c){const k=keysFor(c,$('kfProperty').value).find(k=>k.frame>Number($('kfFrame').value));if(k)moveToKey(k.frame)}};
for(const id of ['curveH1','curveH2'])$(id).addEventListener('pointerdown',e=>{if(!visual(currentClip())||running||exporting||saving)return;e.preventDefault();curveDrag=Number(e.currentTarget.dataset.handle);$('curveSvg').setPointerCapture(e.pointerId)});
$('curveSvg').addEventListener('pointermove',e=>{if(!curveDrag)return;const svg=$('curveSvg'),p=new DOMPoint(e.clientX,e.clientY).matrixTransform(svg.getScreenCTM().inverse());let x=clamp((p.x-22)/171,0,1),y=clamp((105-p.y)/97,0,1);if(curveDrag===1){curveDraft[0]=Math.min(x,curveDraft[2]);curveDraft[1]=Math.min(y,curveDraft[3])}else{curveDraft[2]=Math.max(x,curveDraft[0]);curveDraft[3]=Math.max(y,curveDraft[1])}drawCurve();$('curveHint').textContent='Draft curve · set key to save'});
$('curveSvg').addEventListener('pointerup',()=>{if(!curveDrag)return;curveDrag=null;if(!$('kfRemove').disabled)setKeyframe()});
$('curveSvg').addEventListener('pointercancel',()=>{curveDrag=null;syncKeyInspector(Number($('kfFrame').value))});
$('framePrev').onclick=()=>seekByFrames(-1);
$('frameNext').onclick=()=>seekByFrames(1);
function seekByFrames(n){if(!project)return;manualFocus();setPlaying(false);setTime(time+n/project.fps);timelineNav.reveal(time)}
async function saveChange(path,body){if(saving||running||exporting)return false;saving=true;showStatus();syncInspector();try{while(polling)await new Promise(r=>setTimeout(r,10));if(path.startsWith('/api/projects'))while(previewBusy)await new Promise(r=>setTimeout(r,20));await api(path,body);let s=await api('/api/state');running=s.running;acceptProjectSnapshot(s,true);processEvents(s.events);hasSnapshot=true;return true}catch(e){toast(e.message,true);return false}finally{saving=false;showStatus();syncInspector();}}
async function generateLocalVoiceover(body,batch=false,mayStart=null){
 if(saving||running||exporting||proxyBusy()||visualInspectionBusy()||sourceBusy()||creativeRepairBusy())throw Error('Finish active edits and jobs first');
 setPlaying(false);saving=true;showStatus();syncInspector();
 try{
  while(polling)await new Promise(r=>setTimeout(r,10));
  if(mayStart&&!mayStart())throw Error('Automatic narration cancelled before synthesis');
  const result=await api(batch?'/api/voiceover/scenes':'/api/voiceover',body);
  const state=await api('/api/state');acceptProjectSnapshot(state,true);processEvents(state.events);hasSnapshot=true;
  activeTab='Media';document.querySelector('[data-tab=Media]').click();
  return result;
 }finally{saving=false;showStatus();syncInspector()}
}
async function edit(command,revision=project.revision){return saveChange('/api/edit',{revision,command})}
function makeClip(track,start,duration,text='',style='paper'){return{id:crypto.randomUUID().replaceAll('-',''),track,start,duration,text,asset_id:'',style,color:'#bdec55',motion:'rise',source_in:0,volume:1,x:0,y:0,scale:1}}
const symbols=[['Orbit','◎','orbit'],['Film','▧','cards'],['Steps','▥','steps'],['Rings','◉','rings'],['Spark','✳','spark'],['Tag','◈','stamp'],['Arrow','↗','steps'],['Headline','Aa','paper'],['Cutout','◇','cards'],['Metric card','◔','graphic:metric'],['Data bars','▤','graphic:comparison'],['Portrait columns','▥','graphic:portrait_columns'],['Diagram','⬡','diagram'],...Object.entries(CELEBRATION_STYLES).map(([id,name],i)=>[name,['◉','✣','◌','♧','✦'][i],id])];
function assetGrid(){refreshAudioControls(project,running||exporting||saving);let g=$('assetGrid');g.innerHTML='';let models=activeTab==='Media'?project.assets.map(a=>[a.name,a.kind==='video'?'▷':a.kind==='audio'?'♪':'▧',a]):activeTab==='Text'?[['Headline','Aa','paper'],['Caption','T','paper'],['Stamp','◈','stamp']]:symbols;for(const [name,icon,v]of models){let card=document.createElement('div');card.className='asset-card';let mark=document.createElement('span');mark.className='icon';mark.textContent=icon;if(typeof v==='object'&&v.kind==='image'){const image=new Image();image.src=v.url;image.loading='lazy';image.decoding='async';image.alt='';const fallback=mark;image.onerror=()=>image.replaceWith(fallback);mark=image}let label=document.createElement('small');label.textContent=name;if(v?.source){card.title=v.source.license+' · '+v.source.author+' · Source credits in Find web media';card.dataset.webSource='true';}if(v?.voiceover){card.title=v.voiceover.engine==='elevenlabs'?'Synthetic narration · generated with ElevenLabs':'Synthetic narration · generated locally with Piper';card.dataset.voiceover='true';}card.append(mark,label);g.append(card);card.onclick=async()=>{if(running||exporting)return toast('Wait until the current job finishes');let length=Math.min(3,project.duration-time);if(typeof v==='string'&&Object.hasOwn(CELEBRATION_STYLES,v)){const c=makeClip('Graphics',time,length,'',v);c.motion='none';c.color='#f6c96f';if(await edit({op:'add',clip:c})){select(c.id);setTime(c.start+Math.min(.65,c.duration/2))}return}if(v==='diagram'){const d=diagramPreset(Math.round(length*project.fps)),c=makeClip('Graphics',time,length,d.title,'diagram');c.diagram=d.spec;c.motion='none';if(await edit({op:'add',clip:c})){select(c.id);setTime(c.start+Math.min(1.5,c.duration/2))}return}const preset=graphicPreset(v,Math.round(length*project.fps));if(preset){const c=makeClip('Graphics',time,length,preset.title,'motion_card');c.graphic=preset.spec;c.motion='none';if(await edit({op:'add',clip:c})){select(c.id);setTime(c.start+Math.min(.65,c.duration/2));}return}if(typeof v==='object'){let c=makeClip(v.kind==='audio'?trackForAsset(project,v):'Media',time,v.duration>0?Math.min(v.duration,length):length,name,'media');c.asset_id=v.id;await edit({op:'add',clip:c})}else{let c=makeClip(activeTab==='Text'?'Graphics':'Media',time,length,activeTab==='Text'?'Your text':'',v);await edit({op:'add',clip:c})}}}}
for(const p of document.querySelectorAll('[data-tab]'))p.onclick=()=>{activeTab=p.dataset.tab;document.querySelectorAll('[data-tab]').forEach(x=>x.classList.toggle('selected',x===p));assetGrid()};
$('import').onchange=async()=>{for(const file of $('import').files){const form=new FormData();form.append('file',file);try{await api('/api/upload',form,'POST',null);toast('Imported '+file.name)}catch(e){toast(e.message,true)}}activeTab='Media';document.querySelector('[data-tab=Media]').click();$('import').value=''};
$('trackArea').addEventListener('pointerdown',e=>{
 if(!project||e.button!==0||e.target.closest('.clip'))return;
 manualFocus();setPlaying(false);scrubbing=true;$('trackArea').setPointerCapture(e.pointerId);setTime(timelineNav.timeAt(e.clientX));
});
$('trackArea').addEventListener('pointermove',e=>{if(scrubbing&&project)setTime(timelineNav.timeAt(e.clientX))});
for(const name of ['pointerup','pointercancel','lostpointercapture'])$('trackArea').addEventListener(name,()=>{scrubbing=false});
$('trackArea').addEventListener('dblclick',e=>{if(!e.target.closest('.clip'))timelineNav.center(time)});

$('clipAsset').onchange=()=>{const c=currentClip(),v=$('clipAsset').value,a=project.assets.find(x=>'asset:'+x.id===v);$('sourceField').hidden=!a||a.kind==='image';if(c&&v!=='asset:'+c.asset_id)$('clipSource').value=0};
$('apply').onclick=()=>{const c=currentClip();if(!c)return;const next={...c,text:$('clipText').value,start:framesnap(Number($('clipStart').value)),duration:framesnap(Number($('clipDuration').value)),scale:Number($('clipScale').value),motion:$('clipMotion').value,color:$('clipColor').value};
 if(c.diagram){try{next.diagram=readDiagram()}catch(e){toast(e.message,true);return}}
 if(c.graphic){try{next.graphic=readGraphic(next.text)}catch(e){toast(e.message,true);return}}
 if(!c.graphic&&!c.diagram&&['Scenes','Graphics','Captions'].includes(c.track)&&!$('typographyPanel').hidden){try{next.typography=readTypography()}catch(e){toast(e.message,true);return}}
 applyCelebrationStyle(c,next);
 if(c.track==='Media'){try{next.effects=readMediaEffects(c)}catch(e){toast(e.message,true);return}}
 if(c.track==='Scenes'){next.layout=$('clipLayout').value;next.style=$('clipTheme').value;try{next.transition=readSceneTransition();next.presentation=readPresentation()}catch(e){toast(e.message,true);return}}
 if(c.track==='Media'||['Voice','Music','SFX'].includes(c.track)){const v=$('clipAsset').value,a=project.assets.find(x=>'asset:'+x.id===v);next.asset_id=a?.id||'';if(c.track==='Media')next.style=a?'media':v.startsWith('shape:')?v.slice(6):'orbit';next.source_in=a&&a.kind!=='image'?framesnap(Number($('clipSource').value)):0;if(a&&a.duration>0&&a.kind!=='image'){const max=Math.floor((a.duration-next.source_in)*project.fps+1e-6)/project.fps;next.duration=Math.min(next.duration,max)}if(c.track!=='Media'){next.volume=clamp(Number($('clipVolume').value),0,1);try{Object.assign(next,readAudioFades(next))}catch(e){toast(e.message,true);return}}}
 if(c.track==='Media'){if(next.asset_id!==c.asset_id||next.source_in<c.source_in-1e-6||next.source_in+next.duration>c.source_in+c.duration+1e-6){delete next.effects.active_picture;if(next.effects.foreground_panel){delete next.effects.foreground_panel;delete next.effects.crop_focus_x;delete next.effects.crop_focus_y;delete next.effects.crop_zoom;next.effects.fit='contain';next.effects.ambient=true;}}next.keyframes=reconcileCropKeyframes(c,next,project.assets.find(a=>a.id===next.asset_id));next.effects=clearStaleContextDetail(c,next,project.assets.find(a=>a.id===next.asset_id)).effects;}
 edit({op:'update',clip:next})};
$('remove').onclick=async()=>{if(selected){if(await edit({op:'remove',id:selected}))select(null)}};
$('split').onclick=()=>selected&&edit({op:'split',id:selected,at:framesnap(time)});
$('addText').onclick=()=>edit({op:'add',clip:makeClip('Graphics',time,Math.min(3,project.duration-time),'Your title','paper')});
for(const id of ['undo','redo'])$(id).onclick=()=>saveChange('/api/history/'+id,{});
// Refine uses the exact project/revision captured when the dialog opens.
let revisionContext=null;
$('refine').onclick=()=>{
 if(running||exporting||saving||!project?.clips.length||project?.data_story||project?.research_comparison)return;
 revisionContext={project_id:projectId,revision:project.revision,clip_id:currentClip()?.id||null};
 $('revisionBrief').value='';
 const providers=$('revisionProvider');providers.replaceChildren(...[...$('provider').options].map(o=>o.cloneNode(true)));providers.value=$('provider').value;
 $('revisionSelected').checked=false;$('revisionSelected').disabled=!revisionContext.clip_id;
 resetRevisionSkillsConsent();$('revisionDialog').showModal();$('revisionBrief').focus();
};
$('revisionForm').onsubmit=async e=>{
 e.preventDefault();if(e.submitter?.value==='cancel'){$('revisionDialog').close();return}
 if(!revisionContext||running||exporting||saving||project?.data_story||project?.research_comparison)return;
 const brief=$('revisionBrief').value.trim();if(!brief)return;
 let skillOptions;try{skillOptions=skillsPayload($('revisionProvider').value,'revision')}catch(e){toast(e.message,true);return}
 const payload={...skillOptions,project_id:revisionContext.project_id,revision:revisionContext.revision,brief,provider:$('revisionProvider').value,clip_id:$('revisionSelected').checked?revisionContext.clip_id:null};
 saving=true;$('revisionApply').disabled=true;showStatus();
 try{
  while(polling)await new Promise(r=>setTimeout(r,10));
  await api('/api/revise',payload);
  setPlaying(false);lastFailure=false;presence.reset();presence.updateProject(project);setFollow(true);lastPreviewKey='';
  for(const d of $('workerDots').children)d.classList.remove('active','done');
  for(const w of Object.values(widgets)){w.classList.remove('done','active');w.querySelector('.state').textContent='QUEUED';w.querySelector('.desc').textContent='Awaiting task'}
  workerState={};running=true;$('revisionDialog').close();
 }catch(e){toast(e.message,true)}finally{saving=false;$('revisionApply').disabled=false;showStatus()}
};
async function runGeneration(visualAssetIds=null,subjectFit=false,soundDesign=false,conciseEdit=false,coherentEdit=false,sourceArc=false){
 let ownsAutoSubmission=false,armed=false;
 try{
  const dataStory=dataStoryActive()?dataStoryPayload():null;
  const comparison=researchComparisonActive()?researchComparisonPayload():null;
  const reference=referenceEditActive()?referencePayload(project):null;
  if(reference&&visualAssetIds)throw Error("Reference Edit uses only its two selected local videos.");
  if(comparison&&visualAssetIds)throw Error('Research Comparison uses only reviewed source entries and native visuals.');
  if(dataStory&&visualAssetIds)throw Error("Data Story uses only the exact reviewed values and native visuals.");
  const factPackId=factPackForGeneration();
  const narrate=takeAutoNarrationIntent(!headlessMode&&$('provider').value==='local'&&$('localDesign').value==='fact_explainer'&&!!factPackId,!headlessMode&&!!dataStory,!headlessMode&&!!comparison);
  if(narrate){
   if(saving||running||exporting||autoNarration.busy)throw Error('Finish the existing workflow before auto-narrating.');
   saving=true;ownsAutoSubmission=true;showStatus();
   while(polling)await new Promise(r=>setTimeout(r,10));
   autoNarration.begin({projectId,project,seq,exportAfter:$('autoExport').checked,quality:$('exportQuality').value});armed=true;
  }
  const common={brief:comparison?researchComparisonTitle():dataStory?dataStory.data_story.title:$('brief').value,provider:$('provider').value,duration:Number($('duration').value),local_design:$('provider').value==='local'?$('localDesign').value:'classic'};
  const portraitOptions=highlightsPortraitPayload(common.provider,common.local_design,$('highlightsPortrait').checked&&!$('highlightsPortrait').disabled,visualAssetIds);
  const subjectFitOptions=scopedSubjectFitPayload(project,visualAssetIds,common.provider,subjectFit);
  const soundOptions=scopedSoundDesignPayload(project,visualAssetIds,common.provider,soundDesign);
  const coherentOptions=scopedCoherentEditPayload(project,visualAssetIds,common.provider,coherentEdit);
  const sourceArcOptions=scopedSourceArcPayload(project,visualAssetIds,common.provider,sourceArc,coherentEdit);
  if(sourceArc&&!sourceArcOptions.scoped_source_arc)throw Error('Original source arc requires an explicitly enabled coherent local stock-video edit.');
  const conciseOptions=scopedConciseEditPayload(project,visualAssetIds,common.provider,conciseEdit,coherentEdit);
  if(coherentEdit){
   if(!coherentOptions.scoped_coherent_edit||['highlights','reference_edit','data_story','research_comparison','fact_explainer','sports'].includes(common.local_design))throw Error('Coherent time-lapse edit requires one to three distinct imported local stock-video originals and a compatible montage theme.');
   if(conciseEdit&&!conciseOptions.scoped_concise_edit)throw Error('Invalid coherent concise stock-video scope.');
   const issue=(sourceArc?sourceArcBriefIssue:coherentBriefIssue)(common.brief,Object.values(audioRoles(project)).some(role=>role!=='ignore'),conciseEdit)||coherentDurationIssue(visualAssetIds.map(id=>project.assets.find(a=>a.id===id)),project.fps,common.duration,conciseEdit);
   if(issue)throw Error(issue+' Imported sources remain available for a standard edit.');
  }else if(conciseEdit){
   if(!conciseOptions.scoped_concise_edit||['highlights','reference_edit','data_story','research_comparison','fact_explainer','sports'].includes(common.local_design))throw Error('Concise multi-shot edit requires two or three distinct imported local stock-video sources and a compatible montage theme.');
   const issue=conciseDurationIssue(visualAssetIds.map(id=>project.assets.find(a=>a.id===id)),project.fps,common.duration);
   if(issue)throw Error(issue+' Imported sources remain available for a standard edit.');
  }
  if(soundDesign&&(!soundOptions.scoped_sound_design||['highlights','reference_edit','data_story','research_comparison','fact_explainer','sports'].includes(common.local_design)))throw Error('Original sound design requires the imported local Pexels video scope and a compatible montage theme.');
  if(subjectFit&&(!subjectFitOptions.scoped_subject_fit||['highlights','reference_edit','data_story','research_comparison','fact_explainer','sports'].includes(common.local_design)))throw Error('Smart subject-safe framing requires the imported local Pexels video scope and a compatible montage theme.');
  // Data Story is a separate local-only reviewed workflow: do not send
  // selected skills, asset labels, audio roles, reference or visual scopes.
  let payload;
  if(comparison)payload={...common,...comparison};
  else if(dataStory)payload={...common,...dataStory,share_asset_labels:false};
  else{
   const skillOptions=skillsPayload($('provider').value),sportsDataset=sportsDatasetForGeneration(),sportsMedia=sportsMediaForGeneration();
   payload={...common,...skillOptions,...subjectFitOptions,...soundOptions,...conciseOptions,...coherentOptions,...sourceArcOptions,...portraitOptions,...(factPackId?{topic_fact_pack_id:factPackId}:{}),share_asset_labels:reference?false:$('shareLabels').checked,...(reference?reference:{audio_roles:audioRoles(project),caption_mode:audioCaptionMode()}),...(!reference&&sportsDataset?{sports_dataset:sportsDataset,sports_build_mode:sportsBuildModeForGeneration(),sports_media:sportsMedia,sports_media_confirmed:Object.keys(sportsMedia).length>0}:{}),...(!reference&&visualAssetIds?{visual_asset_ids:visualAssetIds}:!reference&&$('footagePicker').value?{footage_asset_id:$('footagePicker').value}:{})};
  }
  setPlaying(false);lastFailure=false;presence.reset();presence.updateProject(project);setFollow(true);lastPreviewKey='';for(const d of $('workerDots').children)d.classList.remove('active','done');for(const w of Object.values(widgets)){w.classList.remove('done','active');w.querySelector('.state').textContent='QUEUED';w.querySelector('.desc').textContent='Awaiting task'}workerState={};await api('/api/generate',payload);running=true;showStatus()
 }catch(e){if(armed)autoNarration.abandon();toast(e.message,true)}
 finally{if(ownsAutoSubmission){saving=false;showStatus()}}
}
$('run').onclick=()=>runGeneration();
$('stop').onclick=async()=>{
 if(autoNarration.canCancelNarration){
  const accepted=await autoNarration.stopNarration();
  toast(accepted?'Local narration cancellation requested':'Automatic export stopped; check whether narration had already finished');return
 }
 autoNarration.markGenerationCancelled();
 try{await api('/api/cancel',{});toast('Cancellation requested')}catch(e){toast(e.message,true)}
};$('play').onclick=$('previewPlay').onclick=()=>setPlaying(!playing);$('restart').onclick=()=>{manualFocus();setTime(0)};$('scrub').oninput=()=>{manualFocus();setTime(Number($('scrub').value))};document.addEventListener('keydown',e=>{
 if(!project||e.defaultPrevented||e.target.isContentEditable||['INPUT','TEXTAREA','SELECT'].includes(e.target.tagName)||document.querySelector('dialog[open]'))return;
 const mod=e.ctrlKey||e.metaKey,key=e.key.toLowerCase();
 if(mod&&key==='z'){e.preventDefault();$(e.shiftKey?'redo':'undo').click();return}
 if(mod&&key==='y'){e.preventDefault();$('redo').click();return}
 if(mod||e.altKey)return;
 if(e.code==='Space'){e.preventDefault();setPlaying(!playing)}
 else if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();seekByFrames((e.key==='ArrowLeft'?-1:1)*(e.shiftKey?10:1))}
 else if(e.key==='Home'||e.key==='End'){e.preventDefault();manualFocus();setPlaying(false);setTime(e.key==='Home'?0:project.duration-1/project.fps);timelineNav.reveal(time)}
 else if(e.key==='+'||e.key==='='){e.preventDefault();timelineNav.setZoom(timelineNav.level+1)}
 else if(e.key==='-'){e.preventDefault();timelineNav.setZoom(timelineNav.level-1)}
 else if(key==='s'){e.preventDefault();$('split').click()}
 else if(e.key==='Delete'){e.preventDefault();$('remove').click()}
});

function active(p,track,t){return p.clips.filter(c=>c.track===track&&frameContains(c,t))}
function round(ctx,x,y,w,h,r){ctx.beginPath();ctx.roundRect(x,y,w,h,r);ctx.closePath()}
function textWrap(ctx,text,max){let lines=[],line='';for(let word of text.split(/\s+/)){if(ctx.measureText(word).width>max){let chunk='';for(const char of word){if(ctx.measureText(chunk+char).width>max&&chunk){if(line){lines.push(line);line=''}lines.push(chunk);chunk=char}else chunk+=char}word=chunk}if(ctx.measureText((line?line+' ':'')+word).width>max&&line){lines.push(line);line=word}else line+=(line?' ':'')+word}if(line)lines.push(line);return lines}
function fitText(ctx,text,maxWidth,maxLines,initial=112){let size=initial,lines=[];do{ctx.font=`italic 900 ${size}px Georgia,serif`;lines=textWrap(ctx,text,maxWidth);if(lines.length<=maxLines)break;size-=5}while(size>=38);return{size,lines:lines.slice(0,maxLines)}}
function paper(ctx,ink,accent){ctx.fillStyle=ink?'#25164a':'#f4c983';ctx.fillRect(0,0,1080,1920);ctx.save();ctx.globalAlpha=.105;ctx.fillStyle=ink?'#b99cfd':'#854822';for(let i=0;i<1600;i++){let x=(i*2437)%1080,y=(i*7879)%1920;ctx.fillRect(x,y,1+(i%3),1+(i%2))}ctx.restore();ctx.strokeStyle=ink?'#715999':'#b88c55';ctx.lineWidth=2;ctx.strokeRect(40,40,1000,1840);ctx.fillStyle=accent;ctx.fillRect(74,88,12,62);ctx.fillStyle=ink?'#ecd5fd':'#4c301c';ctx.font='700 27px system-ui';ctx.fillText('E D I T   G E N J U T S U',104,111);ctx.font='400 20px system-ui';ctx.fillText('MOTION NOTES  /  ORIGINAL EDIT',105,143)}
const paperCache=new Map();
function paperCached(ctx,canvas,ink,accent){const id=`${canvas.width}x${canvas.height}:${ink}:${accent}`;let bg=paperCache.get(id);if(bg){paperCache.delete(id);paperCache.set(id,bg)}else{bg=document.createElement('canvas');bg.width=canvas.width;bg.height=canvas.height;const b=bg.getContext('2d',{alpha:false});b.setTransform(bg.width/1080,0,0,bg.height/1920,0,0);paper(b,ink,accent);paperCache.set(id,bg);if(paperCache.size>3)paperCache.delete(paperCache.keys().next().value)}ctx.drawImage(bg,0,0,1080,1920)}
function shape(ctx,c,t,accent,fps,spec){const m=motion(c,t,fps),style=c.style||'orbit';ctx.save();ctx.translate(540+m.x,spec.mediaY+m.y);ctx.scale(m.s*spec.mediaScale,m.s*spec.mediaScale);ctx.globalAlpha=m.alpha;ctx.fillStyle=accent;ctx.strokeStyle=accent;ctx.lineJoin='round';let a=(t-c.start+(c.motion_offset||0))*.4;ctx.rotate(Math.sin(a)*.07+m.rotation);ctx.fillStyle='#36224f';round(ctx,-383,-320,766,640,12);ctx.fill();ctx.fillStyle=accent;ctx.save();ctx.rotate(-.07);ctx.fillRect(-355,-291,710,582);ctx.restore();ctx.fillStyle='#ead4a8';ctx.strokeStyle='#3f2652';ctx.lineWidth=10;round(ctx,-275,-214,550,428,18);ctx.fill();ctx.stroke();ctx.strokeStyle='#382247';ctx.fillStyle='#382247';if(style==='rings'||style==='orbit'){for(let r=200;r>=55;r-=48){ctx.beginPath();ctx.ellipse(0,0,r,r*.63,a+r/200,0,Math.PI*2);ctx.stroke()}ctx.fillStyle=accent;ctx.beginPath();ctx.arc(Math.cos(a)*174,Math.sin(a)*123,34,0,Math.PI*2);ctx.fill();ctx.stroke()}else if(style==='steps'){for(let k=0;k<5;k++){ctx.fillStyle=k%2?accent:'#412b58';ctx.fillRect(-230+k*86,130-k*64,70,50+k*54)}ctx.strokeStyle='#3f2652';ctx.lineWidth=16;ctx.beginPath();ctx.moveTo(-210,133);ctx.lineTo(204,-135);ctx.lineTo(134,-132);ctx.moveTo(204,-135);ctx.lineTo(192,-63);ctx.stroke()}else if(style==='cards'){for(let k=0;k<3;k++){ctx.save();ctx.translate(-130+k*130,(-1)**k*36);ctx.rotate((-1)**k*.15);ctx.fillStyle=k%2?accent:'#593d78';round(ctx,-82,-130,164,260,10);ctx.fill();ctx.stroke();ctx.fillStyle='#f9dfb1';ctx.fillRect(-58,-104,116,112);ctx.restore()}}else{ctx.beginPath();for(let i=0;i<16;i++){const r=i%2?80:180,th=i*Math.PI/8+a;const x=Math.cos(th)*r,y=Math.sin(th)*r;i?ctx.lineTo(x,y):ctx.moveTo(x,y)}ctx.closePath();ctx.fill();ctx.stroke();ctx.fillStyle=accent;ctx.beginPath();ctx.arc(0,0,50,0,Math.PI*2);ctx.fill()}ctx.restore()}
async function loadAsset(a,strict=false){
 if(strict&&a.kind==='video'){
  if(!strictVideoCache)throw Error('Strict video export cache is unavailable');
  return loadVisualAsset(a,true,strictVideoCache);
 }
 return loadVisualAsset(a,strict,cache);
}
// Original native images are export-only; the per-job server validates
// exact decoder PTS, dimensions and the authorized active composition.
// No browser proxy, held texture, or arbitrary source URL is used.
async function loadNativeOriginalFrame(asset,clip,t,p){
 const timing=exportVideoTiming?.[asset.id],meta=timing?.native_original;
 if(!meta||!Number.isSafeInteger(nativeOutputFrame)||!Number.isSafeInteger(meta.width)||!Number.isSafeInteger(meta.height)||meta.width<=0||meta.height<=0||meta.width*meta.height>8294400||!Number.isFinite(meta.duration)||meta.duration<=0)throw Error('Native original decoder metadata missing or invalid');
 if(exportCancelled)throw Error('Export cancelled');
 const expected=expectedVideoFrame(timing,seekTarget(meta.duration,clip.source_in+t-clip.start));
 const ac=new AbortController();nativeFrameAbort=ac;const fetchDeadline=setTimeout(()=>ac.abort(),35000);
 let image,objectUrl;
 try{
  const response=await fetch(`/api/export/${exportId}/original-frame`,{method:'POST',signal:ac.signal,headers:{'x-eg-token':token,'x-eg-project':projectId,'content-type':'application/json'},body:JSON.stringify({output_frame:nativeOutputFrame,composition_frame:Math.round(t*p.fps),clip_id:clip.id,expected_index:expected.index})});
  if(!response.ok){const j=await response.json().catch(()=>({}));throw Error(j.error||'Native original frame decode failed');}
  if(response.headers.get('content-type')!=='image/png'||response.headers.get('x-eg-source-index')!==String(expected.index)||response.headers.get('x-eg-source-width')!==String(meta.width)||response.headers.get('x-eg-source-height')!==String(meta.height)||response.headers.get('x-eg-source-pts')===null||Math.abs(Number(response.headers.get('x-eg-source-pts'))-expected.pts)>1e-7||!Number.isFinite(Number(response.headers.get('x-eg-source-pts'))))throw Error('Native original frame metadata mismatch');
  const blob=await response.blob();if(blob.size<32||blob.size>32*1024*1024)throw Error('Native original frame exceeds image bounds');
  if(exportCancelled)throw Error('Export cancelled');
  image=new Image();image.nativeOriginalVideo=true;objectUrl=URL.createObjectURL(blob);image.src=objectUrl;
  let timer;try{await Promise.race([image.decode(),new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('Native original frame image decode timed out')),10000)})])}finally{clearTimeout(timer)}
  if(exportCancelled)throw Error('Export cancelled');
  if(image.naturalWidth!==meta.width||image.naturalHeight!==meta.height)throw Error('Native original image dimensions mismatch');
  return image;
 }finally{clearTimeout(fetchDeadline);if(objectUrl)URL.revokeObjectURL(objectUrl);if(nativeFrameAbort===ac)nativeFrameAbort=null}
}
// All composition profiles use the same 1080×1920 coordinates in preview and export.
const layouts={
 editorial:{labelY:285,titleY:405,titleX:540,align:'center',size:125,lines:3,width:850,mediaY:1060,mediaScale:1,graphicY:1450,captionY:1610,underline:700},
 hero:{labelY:1120,titleY:1235,titleX:540,align:'center',size:100,lines:2,width:900,mediaY:660,mediaScale:1.12,graphicY:1495,captionY:1640,underline:760},
 poster:{labelY:255,titleY:365,titleX:110,align:'left',size:112,lines:2,width:850,mediaY:1050,mediaScale:1.22,graphicY:1510,captionY:1645,underline:510}
};
function resolvePreviewAnchor(c,p,t){
 const boundary=transitionAt(p,t);if(isCompositeTransition(boundary)||(boundary?.alpha||0)>=.975)return null;
 const scene=active(p,'Scenes',t).at(-1),spec=presentationLayout(scene,layouts[scene?.layout]||layouts.editorial,p);
 const m=motion(c,t,p.fps);if(m.alpha<.025)return null;
 if(c.typography&&lineMotion(c.typography,Math.round((t-c.start)*p.fps),Math.round(c.duration*p.fps),0,1,c.track==='Scenes'&&(!c.transition||c.transition.kind==='cut')).alpha<.025)return null;
 let x,y,offX=0,offY=0,scale=m.s,angle=m.rotation;
 if(c.track==='Scenes'){if(scene?.id!==c.id||(spec.fullBleed&&(!spec.showTitle||!c.text?.trim())))return null;x=spec.titleX;y=spec.titleY;offX=spec.align==='left'?38:-Math.min(270,spec.width*.3);offY=-35;}
 else if(c.track==='Media'){const g=mediaGeometry(spec,c);x=g.x;y=g.y;offX=g.anchorX;offY=g.anchorY;scale*=g.scale;angle+=g.tilt;}
 else if(c.track==='Graphics'){if(factCardStyle(c))return factCardAnchor(c,t,p.fps,spec);if(celebrationStyle(c))return celebrationAnchor(c,t,p.fps,spec);if(c.diagram)return diagramAnchor(c,t,p.fps);if(c.graphic)return graphicAnchor(c,t,p.fps);x=(spec.canvasW||1080)/2;y=spec.graphicY;offX=115;angle-=.05;}
 else if(c.track==='Captions'){x=(spec.canvasW||1080)/2;y=spec.captionY;offX=-240;}
 else return null;
 return {x:(x+m.x+scale*(offX*Math.cos(angle)-offY*Math.sin(angle)))/(spec.canvasW||1080),y:(y+m.y+scale*(offX*Math.sin(angle)+offY*Math.cos(angle)))/(spec.canvasH||1920)};
}
let previewOutputBuffer=null,transitionCurrentBuffer=null,transitionOppositeBuffer=null,transitionCache=null;
function sizedBuffer(buffer,canvas){buffer||=document.createElement('canvas');if(buffer.width!==canvas.width||buffer.height!==canvas.height){buffer.width=canvas.width;buffer.height=canvas.height}return buffer}
async function renderComposition(canvas,p,t,strict=false){
 const layers=mediaLayers(p.clips,t);let valid=true;
 const ctx=canvas.getContext('2d',{alpha:false}),scene=active(p,'Scenes',t).at(-1),spec=presentationLayout(scene,layouts[scene?.layout]||layouts.editorial,p),ink=scene?.style==='ink';
 const accent=scene?.color||active(p,'Graphics',t).at(-1)?.color||'#b9e85c';
 ctx.setTransform(canvas.width/(spec.canvasW||1080),0,0,canvas.height/(spec.canvasH||1920),0,0);if(spec.fullBleed){drawCinemaBackdrop(ctx,scene,spec)}else{paperCached(ctx,canvas,ink,accent);ctx.save();
 if(scene){const h=motion(scene,t,p.fps);ctx.translate(spec.titleX+h.x,spec.titleY+h.y);ctx.rotate(h.rotation);ctx.scale(h.s,h.s);ctx.translate(-spec.titleX,-spec.titleY);ctx.globalAlpha=h.alpha}
 ctx.fillStyle=ink?'#f9dfb1':'#43294a';ctx.textAlign=spec.align;ctx.font='600 28px system-ui';ctx.fillText(scene?'A STORY IN MOTION':'YOUR NEXT EDIT',spec.titleX,spec.labelY);
 if(scene?.typography){drawTypography(ctx,scene,t,p.fps,spec,spec.titleX,spec.titleY,strict)}else{let heading=fitText(ctx,scene?.text||'Start with an idea.',spec.width,spec.lines,spec.size);ctx.fillStyle=ink?'#e8d4fd':'#4b2b44';ctx.font=`italic 900 ${heading.size}px Georgia,serif`;heading.lines.forEach((line,i)=>ctx.fillText(line,spec.titleX,spec.titleY+i*heading.size*1.02));
 const hatY=spec.titleY+35+(heading.lines.length-1)*heading.size*1.02;ctx.fillStyle=accent;ctx.fillRect(spec.align==='left'?spec.titleX:540-spec.underline/2,hatY,spec.underline,12)}ctx.restore();}
 // Seek and paint each layer in order, so overlapping clips of the same
 // video source cannot accidentally use the last clip's seek position.
 for(const media of layers){
  if(media.asset_id){try{const asset=p.assets.find(x=>x.id===media.asset_id);if(!asset)throw Error('Unknown source');let loaded;if(strict&&asset.kind==='video'){loaded=exportVideoTiming?.[asset.id]?.native_original?await loadNativeOriginalFrame(asset,media,t,p):await loadStrictVideoFrame(asset,media.source_in+t-media.start,exportVideoTiming?.[asset.id],strictVideoCache,()=>exportCancelled)}else{loaded=await loadAsset(asset,strict);if(asset.kind==='video')await seekVideo(loaded,media.source_in+t-media.start,null);}if(loaded){drawSource(ctx,loaded,media,t,p.fps,spec,accent,canvas.width);continue}valid=false}catch(e){if(strict)throw e;valid=false;console.warn(e.message)}}
  if(spec.fullBleed)drawCinemaShape(ctx,media,t,p.fps,media.color||accent,scene,spec);else shape(ctx,media,t,media.color||accent,p.fps,spec);
 }
 if(!layers.length&&!scene&&!spec.fullBleed){shape(ctx,{style:'orbit',start:0,motion:'drift',scale:1},t,accent,p.fps,spec)}
 if(spec.fullBleed)drawCinemaHeadline(ctx,scene,t,p.fps,spec,strict);
 for(const c of graphicLayers(p.clips,t)){if(factCardStyle(c)){drawFactCard(ctx,c,t,p.fps,spec);continue}if(celebrationStyle(c)){drawCelebration(ctx,c,t,p.fps,spec);continue}if(c.diagram){drawDiagram(ctx,c,t,p.fps,strict);continue}if(c.graphic){drawGraphic(ctx,c,t,p.fps,strict);continue}let m=motion(c,t,p.fps);ctx.save();ctx.globalAlpha=m.alpha;ctx.translate((spec.canvasW||1080)/2+m.x,spec.graphicY+m.y);ctx.scale(m.s,m.s);ctx.rotate(-.05+m.rotation);if(c.typography){drawTypography(ctx,c,t,p.fps,spec,0,0,strict);ctx.restore();continue}ctx.fillStyle=c.color||accent;round(ctx,-220,-42,440,84,7);ctx.fill();ctx.fillStyle='#2b1c44';ctx.font='800 35px system-ui';ctx.textAlign='center';const lines=textWrap(ctx,c.text,400);ctx.fillText(lines[0]||'✦',0,13);ctx.restore()}
 for(const c of active(p,'Captions',t)){let m=motion(c,t,p.fps);ctx.save();ctx.globalAlpha=m.alpha;ctx.translate((spec.canvasW||1080)/2+m.x,spec.captionY+m.y);ctx.scale(m.s,m.s);ctx.rotate(m.rotation);if(c.typography){drawTypography(ctx,c,t,p.fps,spec,0,0,strict);ctx.restore();continue}let fs=48,lines,maxLines=spec.canvasH?2:3;do{ctx.font=`700 ${fs}px system-ui`;lines=textWrap(ctx,c.text,860);if(lines.length<=maxLines)break;fs-=4}while(fs>=28);lines=lines.slice(0,maxLines);const dy=fs*1.25,h=lines.length*dy+44;ctx.fillStyle='#2c1948';round(ctx,-465,-30,930,h,17);ctx.fill();ctx.fillStyle='#fff4de';ctx.textAlign='center';lines.forEach((l,i)=>ctx.fillText(l,0,20+i*dy));ctx.restore()}
 if(!spec.fullBleed){ctx.fillStyle=ink?'#dac3f0':'#624332';ctx.font='600 25px system-ui';ctx.textAlign='left';ctx.fillText('CREATED WITH CARE',74,1840);ctx.textAlign='right';ctx.fillText(`${String(Math.floor(t)).padStart(2,'0')}s`,1005,1840);ctx.textAlign='left';}
 return valid;
}
async function render(canvas,p,t,strict=false){
 const resourceSerial=renderSerial,b=transitionAt(p,t);
 const composite=isCompositeTransition(b);
 // Keep actual source seeks serialized and publish a complete composition only.
 // The opposing frame is held at the exact boundary; no source trim overrun,
 // hidden overlap, or reversal of active video playback.
 if(composite){
  transitionCurrentBuffer=sizedBuffer(transitionCurrentBuffer,canvas);
  transitionOppositeBuffer=sizedBuffer(transitionOppositeBuffer,canvas);
  const opposite=opposingBoundaryFrame(b);
  const currentValid=await renderComposition(transitionCurrentBuffer,p,t,strict);
  const cached=transitionCache;
  let oppositeValid=true;
  if(!(cached&&cached.project===p&&cached.frame===opposite&&cached.width===canvas.width&&cached.height===canvas.height&&cached.serial===resourceSerial&&cached.strict===strict)){
   transitionCache=null;
   oppositeValid=await renderComposition(transitionOppositeBuffer,p,opposite/p.fps,strict);
   if(oppositeValid&&resourceSerial===renderSerial)transitionCache={project:p,frame:opposite,width:canvas.width,height:canvas.height,serial:resourceSerial,strict};
  }
  if(!strict&&(project!==p||resourceSerial!==renderSerial))return false;
  if(!strict&&(!currentValid||!oppositeValid))return 'unavailable';
  const ctx=canvas.getContext('2d',{alpha:false});
  const before=b.frame<b.cut;
  drawCompositeTransition(ctx,canvas,b,before?transitionCurrentBuffer:transitionOppositeBuffer,before?transitionOppositeBuffer:transitionCurrentBuffer);
  return true;
 }
 // Preview is already rendered into a private reusable target. A failed
 // local source must not publish a synthetic fallback as its real preview.
 const valid=await renderComposition(canvas,p,t,strict);
 if(!strict&&(project!==p||resourceSerial!==renderSerial))return false;
 if(!strict&&!valid)return 'unavailable';
 drawSceneTransition(canvas.getContext('2d',{alpha:false}),canvas,p,t);
 return true;
}
let lastPreviewKey='',presentedPreview=null;
const previewNotice=document.createElement('div');
previewNotice.id='previewNotice';previewNotice.setAttribute('role','status');
previewNotice.setAttribute('aria-live','polite');previewNotice.hidden=true;
$('previewFrame').append(previewNotice);
function previewIntent(){
 if(!project)return null;
 const p=project,frame=Math.floor(time*p.fps+1e-6),shortEdge=Number($('previewQuality').value);
 const landscape=p.width===1920&&p.height===1080,w=landscape?shortEdge*16/9:shortEdge,h=landscape?shortEdge:shortEdge*16/9;
 return {p,projectId,frame,w,h,landscape,serial:renderSerial,key:projectId+':'+p.revision+':'+frame+':'+w+':'+renderSerial};
}
function samePreviewProject(a,b){
 return !!a&&!!b&&a.projectId===b.projectId&&a.p.revision===b.p.revision&&a.landscape===b.landscape;
}
function previewState(intent,state){
 const frame=$('previewFrame'),hasPrevious=samePreviewProject(presentedPreview,intent);
 frame.dataset.previewState=state;
 frame.dataset.previewRequestedFrame=String(intent.frame);
 frame.setAttribute('aria-busy',String(state==='loading'));
 if(state==='ready'){
  frame.dataset.previewFrame=String(intent.frame);
  frame.dataset.previewRevision=String(intent.p.revision);
  previewNotice.hidden=true;
  return;
 }
 // While playing, keep prior fully rendered frames flowing without a
 // seeking overlay each frame. Stopped seeks and cold loads remain explicit.
 previewNotice.hidden=state==='loading'&&playing&&hasPrevious;
 previewNotice.classList.toggle('cover',!hasPrevious);
 if(!hasPrevious){
  frame.classList.toggle('preview-landscape',intent.landscape);
  $('previewAspect').textContent=intent.landscape?'16:9':'9:16';
 }
 const requested=framecode(intent.frame/intent.p.fps,intent.p.fps);
 const previous=hasPrevious?' · Showing '+framecode(presentedPreview.frame/intent.p.fps,intent.p.fps):'';
 previewNotice.textContent=state==='error'
  ?'Preview source unavailable. Try a preview proxy or compatible original.'+previous
  :(hasPrevious?'Seeking '+requested+previous:'Preparing local preview · '+requested);
}
function publishPreview(target,intent){
 const canvas=$('canvas');
 // Resize and publish in one synchronous task, never expose the cleared
 // backing canvas while the slower video/image decoder is in flight.
 if(canvas.width!==intent.w||canvas.height!==intent.h){
  canvas.width=intent.w;canvas.height=intent.h;
  canvas.closest('.preview-frame').classList.toggle('preview-landscape',intent.landscape);
  $('previewAspect').textContent=intent.landscape?'16:9':'9:16';
 }
 const ctx=canvas.getContext('2d',{alpha:false});ctx.save();ctx.setTransform(1,0,0,1,0,0);
 ctx.globalAlpha=1;ctx.globalCompositeOperation='source-over';if('filter' in ctx)ctx.filter='none';
 ctx.drawImage(target,0,0,canvas.width,canvas.height);ctx.restore();
 presentedPreview=intent;lastPreviewKey=intent.key;previewState(intent,'ready');
 presence.renderedFrame(intent.p,intent.frame/intent.p.fps);
}
$('previewQuality').onchange=()=>{lastPreviewKey='';requestPreview()};
async function requestPreview(){
 if(!project||exporting)return;
 const intent=previewIntent();
 if(intent.key===lastPreviewKey&&!previewBusy)return;
 if(previewBusy){previewPending=true;previewState(intent,'loading');return;}
 previewBusy=true;previewPending=false;previewState(intent,'loading');
 try{
  previewOutputBuffer=sizedBuffer(previewOutputBuffer,{width:intent.w,height:intent.h});
  const shown=await render(previewOutputBuffer,intent.p,intent.frame/intent.p.fps,false);
  const current=previewIntent();
  if(shown===false||!samePreviewProject(intent,current)||project!==intent.p||intent.serial!==current.serial||intent.w!==current.w||intent.h!==current.h||(!playing&&intent.frame!==current.frame)){
   previewPending=true;presence.invalidatePreview();return;
  }
  if(shown==='unavailable'){
   // Do not retry a broken source in a tight loop. A different seek,
   // quality selection or proxy update may trigger a new request.
   lastPreviewKey=intent.key;previewState(intent,'error');presence.invalidatePreview();return;
  }
  publishPreview(previewOutputBuffer,intent);
 }catch(e){
  console.log(e);const current=previewIntent();
  if(current&&current.key===intent.key){lastPreviewKey=intent.key;previewState(intent,'error');presence.invalidatePreview();}
  else previewPending=true;
 }finally{
  previewBusy=false;if(previewPending&&!exporting)requestAnimationFrame(requestPreview);
 }
}
function syncAudio(syncSeek){
 if(!project)return;const playingIds=new Set();
 if(playing){for(const c of project.clips.filter(c=>['Voice','Music','SFX'].includes(c.track)&&frameContains(c,time))){
  const a=project.assets.find(a=>a.id===c.asset_id);if(!a)continue;
  let v=audioCache.get(c.id),fresh=false;
  if(!v||v._egAsset!==a.id){if(v){v.pause();v.removeAttribute('src');v.load()}v=new Audio(a.url);v._egAsset=a.id;audioCache.set(c.id,v);fresh=true}
  playingIds.add(c.id);const target=Math.max(0,c.source_in+time-c.start);
  v.volume=audioGainAt(c,time-c.start);
  if(syncSeek||fresh){if(Math.abs(v.currentTime-target)>.25||fresh&&target>0)v.currentTime=target;if(v.paused)v.play().catch(()=>{})}
 }}for(const [id,v] of audioCache)if(!playingIds.has(id))v.pause();
}
function tick(now){if(!playing||exporting||!project)return;let dt=Math.min(.2,(now-clockLast)/1000);clockLast=now;if(time+dt>=project.duration){setPlaying(false);setTime(0);timelineNav.reveal(time);return}setTime(time+dt);const seek=now-audioLast>=80;syncAudio(seek);if(seek)audioLast=now;playRaf=requestAnimationFrame(tick)}
$('export').onclick=()=>doExport($('exportQuality').value);
function cancelCurrentExport(){exportCancelled=true;nativeFrameAbort?.abort();$('cancelExport').disabled=true;$('exportProgress').textContent='Cancelling…';if(exportId&&!cancelRequest)cancelRequest=api(`/api/export/${exportId}/abort`,{}).catch(()=>{})}
$('cancelExport').onclick=cancelCurrentExport;
async function doExport(quality,started=null){if(exporting||!project?.clips.length){toast('Generate or edit a project first');return null}exporting=true;presence.invalidatePreview();lastPreviewKey='';exportCancelled=false;exportId=started?.id||null;cancelRequest=null;showStatus();setPlaying(false);$('exportBox').hidden=false;$('resultLink').hidden=true;syncSourceExport();showCreativeReview(null);$('cancelExport').disabled=false;$('renderProgress').value=0;try{while(previewBusy)await new Promise(r=>setTimeout(r,20));if(exportCancelled)throw Error('Export cancelled');let x=started??await api('/api/export',{revision:project.revision,quality,original_decoder:$('originalDecoder').value});exportId=x.id;strictVideoCache=new Map();exportVideoTiming=x.video_timing||{};nativeOutputFrame=null;if(Object.values(exportVideoTiming).some(t=>t.native_original))$('exportProgress').textContent='Native original VP8 frames · verifying source timestamps';const c=document.createElement('canvas');c.width=x.width;c.height=x.height;await streamExportFrames({
 frames:x.frames,isCancelled:()=>exportCancelled,
 capture:async i=>{nativeOutputFrame=i;await render(c,x.project,i/x.project.fps,true);return await new Promise(resolve=>c.toBlob(resolve,'image/jpeg',.93))},
 post:(i,blob)=>api(`/api/export/${exportId}/frame/${i}`,blob,'POST','image/jpeg'),
 onAck:async next=>{$('renderProgress').value=95*next/x.frames;$('exportProgress').textContent=`${next} / ${x.frames} frames`;if((next-1)%15===0)await new Promise(r=>setTimeout(r,0))},
 abort:async()=>{if(exportId&&!cancelRequest)cancelRequest=api(`/api/export/${exportId}/abort`,{}).catch(()=>{});if(cancelRequest)await cancelRequest}
 });if(exportCancelled)throw Error('Export cancelled');$('exportProgress').textContent='Finalizing MP4…';let result=await api(`/api/export/${exportId}/finish`,{});$('renderProgress').value=100;$('exportProgress').textContent=`${result.width} × ${result.height} · verified`;$('resultLink').href=result.url;$('resultLink').download='edit-genjutsu.mp4';$('resultLink').hidden=false;syncSourceExport(result);showCreativeReview(result);toast('Video exported and frame count verified');return result}catch(e){if(exportId&&!cancelRequest)cancelRequest=api(`/api/export/${exportId}/abort`,{}).catch(()=>{});if(cancelRequest)await cancelRequest;const msg=exportCancelled?'Export cancelled':e.message;$('exportProgress').textContent=msg;toast(msg,!exportCancelled);return null}finally{releaseVisualCache(strictVideoCache);strictVideoCache=null;exportVideoTiming=null;nativeOutputFrame=null;nativeFrameAbort?.abort();nativeFrameAbort=null;exporting=false;exportId=null;cancelRequest=null;$('cancelExport').disabled=true;showStatus();syncInspector();requestPreview()}}
installSports();
installSportsResearch(api,toast);
installSportsCapture({api,toast,changed:()=>showStatus(),refresh:async()=>{while(polling)await new Promise(r=>setTimeout(r,10));const s=await api('/api/state');acceptProjectSnapshot(s,true);processEvents(s.events);showStatus();}});
installDiagramInspector();
installCelebrationInspector();
installGraphicInspector(id=>{const c=project?.clips.find(x=>x.id===id&&x.track==="Graphics");if(!c||running||exporting||saving)return;select(id);setTime(c.start+Math.min(c.duration/2,.4));});
installMediaEffectsInspector(async(kind,frames)=>{const c=currentClip();if(!visual(c)||running||exporting||saving)return;try{await edit({op:'update',clip:{...c,keyframes:fadeKeys(c,kind,frames,project.fps)}})}catch(e){toast(e.message,true)}},id=>{const c=project?.clips.find(x=>x.id===id&&x.track==='Media');if(!c||running||exporting||saving)return;select(id);setTime(c.start+Math.min(c.duration/2,.4))});
installPresentationInspector();
installTransitionInspector();
installTypographyInspector();
// Explicit locally controlled headless page, not a separate renderer. The CLI
// starts and owns a normal server export ID before handing it to this bridge.
if(headlessMode){
 const task={phase:'idle',result:null,error:null};
 window.__egHeadless={
  ready:()=>({ready:hasSnapshot&&!!project&&!running&&!saving&&!exporting&&!proxyBusy()&&!visualInspectionBusy()&&!sourceBusy(),projectId,revision:project?.revision??null,hasClips:!!project?.clips.length}),
  start:(job,expectedProject,expectedRevision)=>{
   if(task.phase!=='idle'||!hasSnapshot||running||saving||exporting||proxyBusy()||visualInspectionBusy()||sourceBusy()||projectId!==expectedProject||project?.revision!==expectedRevision||job?.project?.revision!==expectedRevision||!job?.id)return false;
   if(!project.clips.length)return false;
   task.phase='running';
   void doExport(Math.min(job.width,job.height)===720?'720p':'1080p',job).then(result=>{
    if(result){task.phase='done';task.result=result}
    else{task.phase='error';task.error=$('exportProgress').textContent||'Export failed'}
   }).catch(e=>{task.phase='error';task.error=e.message||'Export failed'});
   return true;
  },
  status:()=>({...task,progress:Number($('renderProgress').value)||0,message:$('exportProgress').textContent||''}),
  cancel:()=>{if(task.phase==='running')cancelCurrentExport()}
 };
}
$('provider').addEventListener('change',()=>{$('localDesign').disabled=$('provider').value!=='local';syncFootagePicker();syncHighlightsPortrait(true);showStatus()});
$('localDesign').addEventListener('change',()=>{syncFootagePicker();syncHighlightsPortrait(true);showStatus()});
async function boot(){try{let s=await api('/api/session');token=s.token;setVoiceoverAvailable(s.voiceover,s.elevenlabs_voiceover);setAutoNarrationAvailable(s.voiceover);setEfhubCaptureAvailable(s.efhub_capture);for(const o of $('provider').options){if(!s.providers[o.value]){o.disabled=true;o.textContent+=' (configure first)'}}await poll()}catch(e){toast(e.message,true)}}boot();
