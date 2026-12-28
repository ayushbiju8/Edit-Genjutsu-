// Web sourcing is opt-in and query-only. Search results contain plain text and
// validated source/license links. No third-party images/scripts are loaded
// until a selected source is fetched by the local server and validated.
let ctx, refs, busy=false, state=null, key='', referenceQuery='';
const $=id=>document.getElementById(id);
const htmlTag=(tag,text='',className='')=>{const el=document.createElement(tag);el.textContent=text;if(className)el.className=className;return el};
function link(text,url){const a=htmlTag('a',text);try{const u=new URL(url);if(u.protocol==='https:'&&['commons.wikimedia.org','creativecommons.org','www.youtube.com','www.pexels.com'].includes(u.hostname)){a.href=u.href;a.target='_blank';a.rel='noopener noreferrer';}}catch{}return a;}
function current(){return ctx.getContext();}
function setBusy(on){busy=on;ctx.changed();syncSources();renderButtons();}
function status(text,error=false){refs.status.textContent=text;refs.status.classList.toggle('source-error',error);}
function subjectFitAvailable(){
 const c=current();
 return ['pexels','commons-video'].includes(refs.provider.value)&&c.planner==='local'&&c.scopedVideoCompatible!==false;
}
// Only the automatic continuation of an explicitly selected stock-video
// scope can request the optional local framing mode. Never infer it from
// the current project, or let a malformed/mixed source inventory opt in.
export function scopedSubjectFitPayload(project,ids,provider,requested=false){
 if(requested!==true||provider!=='local'||!Array.isArray(ids)||ids.length<1||ids.length>3||new Set(ids).size!==ids.length)return {};
 const assets=project?.assets||[];
 const selected=ids.map(id=>typeof id==='string'?assets.find(a=>a.id===id&&a.kind==='video'&&typeof a.source?.source_id==='string'&&!a.efhub_capture&&!a.voiceover):null);
 const stockProvider=asset=>asset?.source?.source_id?.startsWith('pexels:')?'pexels':asset?.source?.source_id?.startsWith('commons-video:')?'commons-video':null;
 const sourceProvider=stockProvider(selected[0]);
 if(!sourceProvider||!selected.every(asset=>stockProvider(asset)===sourceProvider))return {};
 return {scoped_subject_fit:true};
}
export function scopedSoundDesignPayload(project,ids,provider,requested=false){
 return scopedSubjectFitPayload(project,ids,provider,requested).scoped_subject_fit?{scoped_sound_design:true}:{};
}
// A concise edit is never a single-source trim. Require distinct original
// provenance as well as distinct local asset IDs, and keep the existing
// same-provider scope checks.
export function scopedConciseEditPayload(project,ids,provider,requested=false){
 if(!Array.isArray(ids)||ids.length<2||!scopedSubjectFitPayload(project,ids,provider,requested).scoped_subject_fit)return {};
 const sources=ids.map(id=>project.assets.find(a=>a.id===id)?.source?.source_id);
 return sources.every(s=>typeof s==='string'&&/^(?:pexels|commons-video):[1-9][0-9]*$/.test(s))&&new Set(sources).size===ids.length?{scoped_concise_edit:true}:{};
}
function renderButtons(){
 if(!refs)return;const valid=state?.key===key;
 const fitAvailable=subjectFitAvailable();
 refs.subjectFitRow.hidden=!fitAvailable;
 refs.subjectFit.disabled=!fitAvailable||busy||current().blocked;
 refs.soundDesign.disabled=!fitAvailable||busy||current().blocked;
 refs.conciseEdit.disabled=!fitAvailable||busy||current().blocked;
 if(!fitAvailable){refs.subjectFit.checked=false;refs.soundDesign.checked=false;refs.conciseEdit.checked=false;}
 refs.search.disabled=busy;refs.auto.disabled=busy;refs.query.disabled=busy;refs.provider.disabled=busy;
 refs.pexelsCredit.hidden=refs.provider.value!=='pexels';
 const knownCommonsAvailable=refs.provider.value==='commons-video';
 refs.commonsPageRow.hidden=!knownCommonsAvailable;
 refs.commonsPageIds.disabled=!knownCommonsAvailable||busy||current().blocked;
 if(!knownCommonsAvailable)refs.commonsPageIds.value='';
 refs.import.disabled=busy||!valid||!refs.results.querySelector('input:checked');
 refs.close.disabled=busy;refs.reference.hidden=!referenceQuery;
 refs.copy.disabled=!current().project?.assets.some(a=>a.source);
}
function renderCredits(){
 if(!refs)return;refs.credits.replaceChildren();
 for(const asset of current().project?.assets||[]){
  const s=asset.source;if(!s)continue;
  const row=htmlTag('li');row.append(htmlTag('strong',s.title),htmlTag('span',s.author||'Creator unspecified'),link(s.license,s.license_url),link('Source page',s.page));refs.credits.append(row);
 }
 refs.credits.hidden=!refs.credits.children.length;
}
// Recommendations are server metadata hints, never import URLs.
// A missing/invalid list cannot silently become the first three results.
export function selectedSourceDefaults(response,provider){
 const candidates=Array.isArray(response?.candidates)?response.candidates:[];
 const known=new Set(candidates.map(c=>c?.id).filter(id=>typeof id==='string'&&id));
 const recommended=Array.isArray(response?.recommended_ids)?response.recommended_ids:[];
 return [...new Set(recommended.filter(id=>typeof id==='string'&&known.has(id)))].slice(0,3);
}
// Auto-generate uses only the server's recommended opaque IDs. Never
// substitute manual rows to meet the minimum or import duplicate sources.
export function conciseDurationIssue(ordered,fps=30,targetDuration=60){
 if(!Number.isInteger(fps)||fps<24||fps>60||!Number.isFinite(targetDuration)||targetDuration<5||targetDuration>60)return 'Choose a target of at least five seconds for a concise edit.';
 const minimum=Math.ceil(fps*1.5);
 const caps=ordered.map((c,i)=>Math.min(Math.floor((c?.duration??NaN)*fps+1e-6),Math.floor(fps*(i===0?2.5:i+1===ordered.length?4.5:3.5))));
 if(ordered.some(c=>!Number.isFinite(c?.duration)||c.duration<=0)||caps.some(n=>!Number.isFinite(n)||n<minimum))return 'Concise edit needs at least 1.5 seconds in each recommended source.';
 if(Math.min(Math.round(targetDuration*fps),caps.reduce((sum,n)=>sum+n,0))<fps*5)return 'Not enough estimated footage for a five-second concise multi-shot edit.';
 return null;
}
export function conciseRecommendationIssue(response,selection,fps=30,targetDuration=60){
 const insufficient='Not enough distinct recommended sources for a concise multi-shot edit.';
 if(!['pexels','commons-video'].includes(selection))return insufficient;
 const ids=selectedSourceDefaults(response,'stock-video');
 if(ids.length<2)return insufficient;
 const ordered=ids.map(id=>response.candidates.find(c=>c?.id===id));
 const sources=ordered.map(c=>c?.source?.source_id);
 if(!sources.every(s=>typeof s==='string'&&s.startsWith(selection+':')&&/^(?:pexels|commons-video):[1-9][0-9]*$/.test(s))||new Set(sources).size!==ids.length)return insufficient;
 return conciseDurationIssue(ordered,fps,targetDuration);
}
export function conciseRecommendationReady(response,selection,fps=30,targetDuration=60){
 return conciseRecommendationIssue(response,selection,fps,targetDuration)===null;
}
// The Commons-video choice is deliberately explicit. The existing stock
// route defaults to Pexels for omitted provider; the image route stays separate.
export function parseKnownCommonsPageIds(raw=''){
 if(typeof raw!=='string'||raw.length>80)throw Error('Enter one to three unique positive Commons file page IDs, separated by commas or spaces.');
 const input=raw.trim();
 if(!input)return [];
 if(!/^[1-9][0-9]*(?:(?:\s*,\s*|\s+)[1-9][0-9]*){0,2}$/.test(input))throw Error('Enter one to three unique positive Commons file page IDs, separated by commas or spaces.');
 const ids=input.split(/(?:\s*,\s*|\s+)/).map(Number);
 if(ids.some(id=>!Number.isSafeInteger(id)||id<=0)||new Set(ids).size!==ids.length)throw Error('Enter one to three unique positive Commons file page IDs within the safe integer range.');
 return ids;
}
export function sourceSearchRoute(selection,targetDuration,knownCommonsPageIds=''){
 if(!['commons','pexels','commons-video'].includes(selection))throw Error('Unknown source provider');
 const endpoint=selection==='commons'?'sources':'stock-video';
 const fields=endpoint==='stock-video'&&Number.isFinite(targetDuration)&&targetDuration>=5&&targetDuration<=60?{target_duration:targetDuration}:{};
 if(selection==='commons-video'){
  fields.provider='commons-video';
  const ids=parseKnownCommonsPageIds(knownCommonsPageIds);
  if(ids.length)fields.commons_page_ids=ids;
 }
 return {endpoint,fields};
}
function discoveryLabel(selection){
 return selection==='pexels'?'Pexels':selection==='commons-video'?'Wikimedia Commons videos':'Wikimedia Commons';
}
function recommendationLabel(selection){
 if(selection==='pexels')return 'Suggested by duration, new 9:16 montage fit and stock metadata · review the actual source';
 if(selection==='commons-video')return 'Suggested by local duration, new 9:16 montage fit and source metadata · review the actual source';
 return 'Suggested by title metadata · review the actual source';
}
function mediaLabel(candidate,selection){
 if(Number.isFinite(candidate.duration)){
  return `${candidate.duration}s · ${selection==='commons-video'?'Commons original silent VP8 WebM candidate · metadata pending actual probe':'silent stock MP4'}`;
 }
 return `${(candidate.bytes/1024/1024).toFixed(1)} MB`;
}
function renderCandidates(){
 refs.results.replaceChildren();
 const candidates=state?.response.candidates||[];
 const recommended=new Set(selectedSourceDefaults(state?.response,state?.provider));
 for(const c of candidates){
  const row=htmlTag('label','','source-result'),check=document.createElement('input');
  check.type='checkbox';check.value=c.id;check.checked=recommended.has(c.id);
  check.addEventListener('change',()=>{if(refs.results.querySelectorAll('input:checked').length>3){check.checked=false;status('Choose up to three sources.',true)}renderButtons()});
  const content=htmlTag('div');
  content.append(htmlTag('strong',c.source.title),htmlTag('span',`${c.source.author||'Creator unspecified'} · ${c.width}×${c.height} · ${mediaLabel(c,state?.selection)}`));
  if(recommended.has(c.id))content.append(htmlTag('span',state?.knownIds?'Explicit file page selection · review the actual source':recommendationLabel(state?.selection)));
  const links=htmlTag('div','','source-links');links.append(link(c.source.license,c.source.license_url),link('Inspect source',c.source.page));content.append(links);row.append(check,content);refs.results.append(row);
 }
 refs.reference.replaceChildren();
 if(referenceQuery){const youtube=new URL('https://www.youtube.com/results');youtube.searchParams.set('search_query',referenceQuery);const commons=new URL('https://commons.wikimedia.org/wiki/Special:MediaSearch');commons.searchParams.set('type','video');commons.searchParams.set('search',referenceQuery);refs.reference.append(htmlTag('span','External reference links (not imported): '),link('YouTube',youtube.href),link('Commons videos',commons.href));}
 renderButtons();
}
async function search(auto=false){
 const q=refs.query.value.trim();if(!q){status('Enter the exact public topic you want to search.',true);return}
 if(busy||current().blocked||!current().project)return;
 const opened=current(),project_id=opened.projectId,revision=opened.project.revision;
 const selection=refs.provider.value;
 let route;
 try{route=sourceSearchRoute(selection,opened.targetDuration,refs.commonsPageIds.value)}catch(e){status(e.message,true);return}
 const {endpoint:provider,fields}=route;
 const subjectFit=auto&&subjectFitAvailable()&&refs.subjectFit.checked; // capture before asynchronous search/import
 const soundDesign=auto&&subjectFitAvailable()&&refs.soundDesign.checked;
 const conciseEdit=auto&&subjectFitAvailable()&&refs.conciseEdit.checked;
 if(conciseEdit){
  if(opened.hasSelectedAudio?.()){status('Concise edit cannot shorten selected audio. Turn off concise mode or change Audio roles before generating. No media imported.',true);return}
  if(['no cuts','uncut','keep entire','full footage','exact duration','do not shorten',"don't shorten"].some(phrase=>q.toLowerCase().includes(phrase))){status('Concise edit conflicts with a full-footage or exact-duration request. No media imported.',true);return}
 }
 const knownIds=fields.commons_page_ids;
 state=null;referenceQuery=q;renderCandidates();setBusy(true);status(knownIds?'Looking up the exact Commons file page IDs…':'Searching licensed visuals…');
 try{
  const response=await ctx.api(`/api/${provider}/search`,{query:q,project_id,revision,...fields});
  if(current().projectId!==project_id||current().project?.revision!==revision)throw Error('Project changed; search again');
  if(knownIds&&(!Array.isArray(response.candidates)||response.candidates.some(c=>!knownIds.some(id=>c?.source?.source_id===`commons-video:${id}`))))throw Error('Known-ID lookup did not return only requested Commons files; no media imported.');
  state={key:`${project_id}:${revision}`,response,query:q,provider,selection,knownIds};renderCandidates();
  if(conciseEdit){const issue=conciseRecommendationIssue(response,selection,opened.project.fps??30,opened.targetDuration);if(issue){status(issue+(knownIds?' Enter other eligible file page IDs or turn off concise mode; no media imported.':' Choose a broader topic or turn off concise mode; no media imported.'),true);return}}
  if(!response.candidates.length){status(knownIds?'No eligible visuals for these exact Commons file page IDs. No automatic discovery attempted.':'No eligible visuals found within the bounded search. Try a broader topic or inspect reference links.');return}
  const suggested=selectedSourceDefaults(response,provider);
  const suggestedText=knownIds
   ?`Selected ${suggested.length} eligible Commons file pages from your exact IDs, not automatic discovery. Review the source pages; actual media is verified on import.`
   :selection==='commons-video'
   ?`Suggested ${suggested.length} Commons video candidates using estimated duration, new 9:16 montage fit and source metadata. Silent VP8 and reuse eligibility are verified on import; review the source pages.`
   :selection==='pexels'
    ?`Suggested ${suggested.length} stock clips using estimated duration, new 9:16 montage fit and provider metadata. Review actual source links; footage is verified only after import.`
    :`Suggested ${suggested.length} distinct title-metadata matches; review source links. This is not visual recognition.`;
  status(`${response.candidates.length} eligible visual results (${knownIds?'manual Commons file page lookup':response.discovery||discoveryLabel(selection)}). ${suggested.length?suggestedText:'No valid suggestions; choose sources manually.'}`);
  if(auto&&suggested.length)await importSelected(true,subjectFit,soundDesign,conciseEdit);
 }catch(e){status(e.message,true)}
 finally{setBusy(false)}
}
async function importSelected(generate=false,subjectFit=false,soundDesign=false,conciseEdit=false){
 const snap=state;
 if(!snap||snap.key!==key)throw Error('Search again before importing');
 const ids=generate?selectedSourceDefaults(snap.response,snap.provider):[...refs.results.querySelectorAll('input:checked')].slice(0,3).map(x=>x.value);
 if(generate&&conciseEdit){const c=current(),issue=conciseRecommendationIssue(snap.response,snap.selection,c.project?.fps??30,c.targetDuration);if(issue)throw Error(issue+' No media imported.');}
 if(!ids.length)return;
 setBusy(true);status('Downloading and verifying selected original media…');
 try{
  const {projectId,project}=current();
  const response=await ctx.api(`/api/${snap.provider||'sources'}/import`,{search_id:snap.response.search_id,ids,project_id:projectId,revision:project.revision});
  // Refresh the exact active project before sending generation. No stale
  // snapshot/hidden project can be targeted by the automatic continuation.
  await ctx.refresh();
  if(current().projectId!==projectId||current().project?.revision!==response.revision)throw Error('Sources imported, but the project changed. Generate manually when ready.');
  state=null;renderCandidates();renderCredits();
  status(`Imported ${response.assets.length} licensed visuals. Credits are saved with this project.`);
  if(generate){refs.dialog.close();setBusy(false);await ctx.generate(snap.query,response.assets.map(a=>a.id),subjectFit&&snap.provider==='stock-video',soundDesign&&snap.provider==='stock-video',conciseEdit&&snap.provider==='stock-video');}
 }catch(e){state=null;renderCandidates();status(e.message,true)}
 finally{setBusy(false)}
}
function creditsText(){
 return (current().project?.assets||[]).filter(a=>a.source).map(a=>{const s=a.source;return `${s.title}\nCreator/credit: ${s.author||'Unspecified'}\nSource: ${s.page}\nLicense: ${s.license} — ${s.license_url}\nMay be edited, cropped or animated in video.\n`;}).join('\n');
}
function downloadCredits(text){const url=URL.createObjectURL(new Blob([text],{type:'text/plain;charset=utf-8'}));const a=document.createElement('a');a.href=url;a.download='edit-genjutsu-source-credits.txt';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000)}
export function initSources(options){
 ctx=options;
 const button=htmlTag('button','◎ Find web media','small-btn');button.id='findWebMedia';button.title='Search and import freely reusable visuals with credits';button.type='button';
 document.querySelector('.assets>.pills').append(button);
 const dialog=document.createElement('dialog');dialog.id='webSourceDialog';
 // Static markup only; all external metadata uses textContent.
 dialog.innerHTML=`<h2>Find visuals for a topic</h2><p class="muted">Only the public topic below is sent to the selected source for automatic discovery. For an exact Commons file page ID lookup, only the entered public IDs are sent to Commons; the topic remains a local brief. New 9:16 montage dimensions and selected target duration are used locally for stock recommendations, never sent to external providers. No project files or filenames are sent. Wikimedia Commons images may use Openverse for discovery. Keyless Commons video search returns bounded silent VP8 WebM candidates to review; the local server verifies actual media on import. Optional Pexels uses a server-side API key. YouTube links remain references only.</p><label for="sourceProvider">Source <select id="sourceProvider"><option value="commons">Wikimedia Commons images / Openverse</option><option value="commons-video">Wikimedia Commons silent VP8 videos (no API key)</option><option value="pexels">Pexels silent stock videos (server API key)</option></select></label><p id="sourcePexelsCredit" hidden><a href="https://www.pexels.com" target="_blank" rel="noopener noreferrer">Stock footage provided by Pexels</a></p><label for="sourceTopic">Search topic</label><input id="sourceTopic" maxlength="160" placeholder="e.g. monsoon waterfalls in Kerala"><div id="sourceCommonsPageRow" hidden><label for="sourceCommonsPageIds">Known Commons file page IDs (optional; manual source lookup, not automatic discovery)</label><input id="sourceCommonsPageIds" maxlength="80" placeholder="e.g. 123456, 789012" disabled><p class="muted">Enter 1–3 distinct positive numerical file page IDs, not URLs or filenames. This checks only those exact pages for eligible silent VP8 video; no automatic search fallback. Leave blank for automatic discovery. The topic remains the local edit brief. Find + generate uses your manual source selection for an autonomous native edit, not automatic discovery.</p></div><div class="source-actions"><button id="sourceSearch" type="button">Search &amp; review</button><button id="sourceAuto" class="primary" type="button">Find + generate edit</button></div><div id="sourceSubjectFitRow" hidden><label><input id="sourceSubjectFit" type="checkbox" disabled> Smart subject-safe portrait framing (use full source if crop is uncertain)</label><p class="muted">Optional local framing for the automatic stock-video edit; does not change search or import. Sampled evidence is not guaranteed subject detection.</p><label><input id="sourceSoundDesign" type="checkbox" disabled> Original quiet sound design (air texture and cut accents, no music)</label><p class="muted">Optional local sound design for an otherwise silent edit; selected audio roles and explicit silence are preserved.</p><label><input id="sourceConciseEdit" type="checkbox" disabled> Concise multi-shot edit (may be shorter than target; requires 2–3 distinct sources)</label><p class="muted">Uses 2–3 recommended originals (each at least 1.5 s). Keeps a short opener, up to 7 s total for two sources or 10.5 s for three, with at least 5 s of verified capacity. May be shorter than the target; selected audio and exact-duration requests need standard mode.</p></div><p class="muted">Find + generate automatically imports up to 3 eligible visuals (Commons images use distinct title-metadata suggestions, not visual recognition; Commons video and Pexels locally rank estimated duration, new 9:16 montage fit and source metadata; manual results remain in provider order), uses this topic as the creative brief, and replaces the current timeline (undo available). Check licenses/source pages before publishing; exported source credits must accompany the video.</p><div id="sourceStatus" role="status"></div><div id="sourceResults" class="source-results"></div><div id="sourceReferences" class="source-links" hidden></div><h3>Imported source credits</h3><ul id="sourceCredits" class="source-credits"></ul><div class="source-actions"><button id="sourceCopy" type="button">Save credits</button><button id="sourceClose" type="button">Close</button><button class="primary" id="sourceImport" type="button" disabled>Import selected</button></div>`;
 document.body.append(dialog);
 const creditLink=htmlTag('a','↓ Source credits');creditLink.id='sourceExportLink';creditLink.hidden=true;creditLink.download='edit-genjutsu-source-credits.txt';$('resultLink').after(creditLink);
 refs={button,dialog,query:$('sourceTopic'),provider:$('sourceProvider'),pexelsCredit:$('sourcePexelsCredit'),commonsPageRow:$('sourceCommonsPageRow'),commonsPageIds:$('sourceCommonsPageIds'),search:$('sourceSearch'),auto:$('sourceAuto'),subjectFitRow:$('sourceSubjectFitRow'),subjectFit:$('sourceSubjectFit'),soundDesign:$('sourceSoundDesign'),conciseEdit:$('sourceConciseEdit'),status:$('sourceStatus'),results:$('sourceResults'),reference:$('sourceReferences'),credits:$('sourceCredits'),copy:$('sourceCopy'),close:$('sourceClose'),import:$('sourceImport'),creditLink};
 button.onclick=()=>{if(current().blocked||busy||!current().project)return;refs.query.value='';refs.commonsPageIds.value='';refs.provider.value='commons';refs.subjectFit.checked=false;refs.soundDesign.checked=false;refs.conciseEdit.checked=false;state=null;referenceQuery='';renderCandidates();renderCredits();status('');dialog.showModal();refs.query.focus()};
 refs.provider.onchange=()=>{state=null;referenceQuery='';refs.commonsPageIds.value='';refs.subjectFit.checked=false;refs.soundDesign.checked=false;refs.conciseEdit.checked=false;renderCandidates();status('')};
 refs.commonsPageIds.oninput=()=>{state=null;referenceQuery='';renderCandidates();status('')};
 refs.commonsPageIds.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();void search(false)}};
 refs.search.onclick=()=>void search(false);
 refs.auto.onclick=()=>void search(true);
 refs.query.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();void search(false)}};
 refs.import.onclick=()=>{void importSelected(false).catch(e=>status(e.message,true))};
 refs.close.onclick=()=>dialog.close();
 refs.copy.onclick=()=>downloadCredits(creditsText());
 dialog.addEventListener('cancel',e=>{if(busy)e.preventDefault()});
 syncSources();
}
export function sourceBusy(){return busy}
export function syncSources(){
 if(!refs)return;
 const c=current(),next=`${c.projectId}:${c.project?.revision}`;
 if(key!==next){key=next;if(!busy){state=null;renderCandidates()}renderCredits()}
 refs.button.disabled=busy||c.blocked||!c.project;renderButtons();
}
export function syncSourceExport(result=null){
 if(!refs)return;
 const url=result?.credits_url;
 if(typeof url==='string'&&/^\/exports\/[a-f0-9]{32}\.credits\.txt$/.test(url)){
   refs.creditLink.href=url;refs.creditLink.hidden=false;
 }else{refs.creditLink.removeAttribute('href');refs.creditLink.hidden=true;}
}
