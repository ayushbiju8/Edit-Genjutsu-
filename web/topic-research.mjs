// Public-topic research accepts only user-authorized queries and reviewed
// bounded native fact packs. Wikidata text remains untrusted plain text.
const $=id=>document.getElementById(id);
const node=(tag,text='',cls='')=>{const el=document.createElement(tag);el.textContent=text;if(cls)el.className=cls;return el};
export const FACT_DESIGN='fact_explainer';
let ctx,ui,busy=false,key='',searchResult=null,pack=null,reviewed=false,photoState='idle',visualIds=null,modalSubmitting=false;
function currentKey(){const c=ctx.getContext();return c.project&&c.projectId?c.projectId+':'+c.project.revision:''}
function active(){return $('provider').value==='local'&&$('localDesign').value===FACT_DESIGN}
export function validExactQid(value){return typeof value==='string'&&/^Q[1-9]\d{0,11}$/.test(value.trim())}
function exactQidMode(){return ui.mode.value==='qid'}
function applyLookupMode(){
 const qid=exactQidMode();
 ui.topic.placeholder=qid?'e.g. Q243':'e.g. Saturn, Eiffel Tower, Kerala';
 ui.search.textContent=qid?'Look up exact Wikidata item':'Search public facts';
}
function validTopic(){const t=ui.topic.value.trim();return !!t&&(exactQidMode()?validExactQid(t):t.length<=160)}
function inputStatus(){
 if(exactQidMode()&&ui.topic.value.trim()&&!validTopic())return 'Enter one exact public QID, such as Q243 (uppercase Q followed by 1–12 digits, no leading zero).';
 return exactQidMode()?'Approve this exact public QID before looking it up.':'Approve this public topic before searching.';
}
function status(text,error=false){ui.status.textContent=text;ui.status.classList.toggle('topic-error',error)}
export function canonicalWikidataLink(url){
 try{
  const u=new URL(url);
  if(u.protocol==='https:'&&u.hostname==='www.wikidata.org'&&!u.port&&!u.username&&!u.password&&!u.search&&(!u.hash||/^#P[1-9]\d{0,19}$/.test(u.hash))&&/^\/(?:wiki|entity)\/[QP][1-9]\d{0,19}$/.test(u.pathname))return u.href;
 }catch{}
 return null;
}
function sourceLink(text,url){const a=node('a',text),safe=canonicalWikidataLink(url);if(safe){a.href=safe;a.target='_blank';a.rel='noopener noreferrer'}else a.textContent=text+' (unavailable)';return a}
export function chooseExactCandidate(result){
 const hit=result?.exact_match_id;
 return typeof hit==='string'&&(result.candidates||[]).filter(c=>c.id===hit).length===1?hit:null;
}
function resetResults(){
 searchResult=null;pack=null;reviewed=false;photoState='idle';visualIds=null;ui.photos.checked=false;ui.photosRow.hidden=true;ui.photosLabel.textContent='Find licensed Wikimedia Commons photos of this selected public entity before generating. The label is sent to public image search; after import, the same entity is rechecked.';
 ui.candidates.replaceChildren();ui.facts.replaceChildren();ui.review.checked=false;ui.reviewRow.hidden=true;
}
function setBusy(on){busy=on;ctx.changed();syncTopicResearch()}
function renderButtons(){
 if(!ui)return;
 const valid=!!currentKey()&&key===currentKey(),blocked=ctx.getContext().blocked;
 ui.open.disabled=!currentKey()||busy||blocked;
 ui.search.disabled=busy||blocked||!ui.auth.checked||!validTopic();
 ui.topic.disabled=ui.mode.disabled=ui.auth.disabled=busy;ui.close.disabled=busy;
 ui.resolve.disabled=busy||blocked||!valid||!searchResult||!ui.candidates.querySelector('input:checked');
 ui.review.disabled=busy||blocked||!valid||!pack;
 ui.photos.disabled=busy||blocked||!valid||!pack;
 ui.generate.disabled=busy||blocked||!valid||!pack||!reviewed;
 ui.open.textContent=pack&&valid?'✓ Review '+pack.label:'◎ Research public topic';
}
function renderCandidates(result,requireSelection=false){
 ui.candidates.replaceChildren();
 const exact=requireSelection?null:chooseExactCandidate(result);
 for(const c of result.candidates||[]){
  const row=node('label','','topic-candidate'),radio=node('input');radio.type='radio';radio.name='topic-candidate';radio.value=c.id;radio.checked=c.id===exact;
  radio.onchange=()=>{pack=null;reviewed=false;photoState='idle';visualIds=null;ui.photos.checked=false;ui.photosRow.hidden=true;ui.review.checked=false;ui.reviewRow.hidden=true;ui.facts.replaceChildren();renderButtons()};
  const detail=node('div');detail.append(node('strong',c.label+' · '+c.entity_id),node('p',c.description||'No description available','muted'),sourceLink('Entity source',c.source_url));
  row.append(radio,detail);ui.candidates.append(row);
 }
 renderButtons();
}
function renderFacts(result){
 ui.facts.replaceChildren();
 if(!result?.id||!Array.isArray(result.facts)||!result.facts.length)throw Error('No supported source facts available. Choose a different public topic.');
 ui.facts.append(node('h3',result.label+' · '+result.entity_id));
 const meta=node('div','','topic-source');meta.append(sourceLink('Wikidata entity',result.source_url),node('span','CC0 structured data · source revision '+String(result.entity_revision)));
 ui.facts.append(meta,node('p','Only these structured source values will be used for the factual explainer. Review the source before publishing; reference counts do not prove independent verification.','muted'));
 const list=node('div','','topic-fact-list');
 for(const fact of result.facts){
  const row=node('article','','topic-fact');
  row.append(node('span',String(fact.label)),node('strong',String(fact.value)+(fact.unit?' '+fact.unit:'')));
  const foot=node('small',fact.property_id+' · '+String(fact.reference_count??0)+' listed reference(s)');
  foot.append(document.createTextNode(' · '),sourceLink('Source entity',fact.source_url||result.source_url));
  row.append(foot);list.append(row);
 }
 ui.facts.append(list);ui.reviewRow.hidden=false;ui.photosRow.hidden=false;ui.review.checked=false;reviewed=false;renderButtons();
}
async function resolve(candidateId=null){
 if(!searchResult||key!==currentKey()||busy)return;
 const project=ctx.getContext(),requestKey=key;
 const candidate=candidateId||ui.candidates.querySelector('input:checked')?.value;
 if(!candidate)return;
 setBusy(true);status('Reading the exact public entity and its supported facts…');
 try{
  const result=await ctx.api('/api/topic-research/resolve',{search_id:searchResult.search_id,candidate_id:candidate,project_id:project.projectId,revision:project.project.revision});
  if(currentKey()!==requestKey||key!==requestKey||result.project_id!==project.projectId||result.revision!==project.project.revision)throw Error('Project changed. Research again before generating.');
  pack=result.fact_pack;renderFacts(pack);
  status('Fact pack ready. Review values and source links, then explicitly generate.');
 }catch(e){pack=null;reviewed=false;ui.facts.replaceChildren();ui.reviewRow.hidden=true;status(e.message,true)}
 finally{setBusy(false)}
}
async function lookup(){
 const topic=ui.topic.value.trim(),project=ctx.getContext(),qid=exactQidMode();
 if(busy||project.blocked||!project.project||!ui.auth.checked||!validTopic())return;
 resetResults();key=currentKey();const requestKey=key;setBusy(true);status(qid?'Looking up the exact public Wikidata item…':'Searching public Wikidata entity names…');
 let exact=null;
 try{
  const result=await ctx.api('/api/topic-research/search',{topic,...(qid?{exact_qid:true}:{}),authorized:true,project_id:project.projectId,revision:project.project.revision});
  if(currentKey()!==requestKey||key!==requestKey||result.project_id!==project.projectId||result.revision!==project.project.revision)throw Error('Project changed. Enter the topic again.');
  searchResult=result;renderCandidates(result,qid);
  exact=qid?null:chooseExactCandidate(result);
  status(result.candidates?.length?(qid?'Review the returned item name, description and QID, then explicitly select it before reading facts.':exact?'Unique exact name matched. Checking its facts…':'Choose the intended entity; no facts are inferred from a similar name.'):'No matching public entity found. Try another exact name or an explicit QID.');
 }catch(e){const message=String(e.message||e);status(!qid&&message.includes('Wikidata')?message+' If you know the exact public Wikidata QID, choose Exact Wikidata QID and approve a separate lookup. No automatic fallback.':message,true)}
 finally{setBusy(false)}
 // Only an unambiguous exact server match permits automatic resolution.
 if(exact&&currentKey()===requestKey)await resolve(exact);
}
// Compare the full source snapshot, including every statement and reference.
 // Only transient IDs, query spelling, and retrieval timestamp can differ.
 function stable(value){
  if(Array.isArray(value))return value.map(stable);
  if(value&&typeof value==='object')return Object.fromEntries(Object.keys(value).sort().map(k=>[k,stable(value[k])]));
  return value;
 }
 export function sameReviewedFactPack(a,b){
  const snapshot=p=>{const {id,topic,retrieved_unix_seconds,...factData}=p||{};return JSON.stringify(stable(factData))};
  return !!a?.id&&!!b?.id&&a.entity_id===b.entity_id&&Array.isArray(a.facts)&&a.facts.length>0&&snapshot(a)===snapshot(b);
 }
 export function recommendedPhotoIds(result){
  const valid=new Set((result?.candidates||[]).map(x=>x.id).filter(x=>typeof x==='string'&&x));
  return [...new Set((Array.isArray(result?.recommended_ids)?result.recommended_ids:[]).filter(x=>valid.has(x)))].slice(0,3);
 }
 function contextIs(projectId,revision){
  const c=ctx.getContext();return c.projectId===projectId&&c.project?.revision===revision;
 }
 async function acquirePhotos(){
  if(!pack||!reviewed||key!==currentKey()||!ui.photos.checked||photoState==='ready'||busy)return false;
  const old=structuredClone(pack),opened=ctx.getContext(),projectId=opened.projectId,rev=opened.project.revision;
  const narrate=$('factAutoNarrate').checked,lookupMode=ui.mode.value;
  setBusy(true);status('Searching licensed photos of the reviewed entity…');
  try{
   const results=await ctx.api('/api/sources/search',{query:old.label,project_id:projectId,revision:rev});
   if(!contextIs(projectId,rev))throw Error('Project changed during photo search; review again.');
   const ids=recommendedPhotoIds(results);
   if(!ids.length){
    photoState='ready';visualIds=null;
    status('No new eligible photo recommendations. Using existing matching visuals, if any, otherwise abstract cards.');
    return true;
   }
   status('Importing '+ids.length+' recommended licensed photos…');
   const imported=await ctx.api('/api/sources/import',{search_id:results.search_id,ids,project_id:projectId,revision:rev});
   const newRev=imported.revision,newIds=(imported.assets||[]).map(a=>a.id);
   if(newRev!==rev+1||newIds.length!==ids.length||new Set(newIds).size!==newIds.length||newIds.some(id=>typeof id!=='string'||!id))throw Error('Photo import returned an unexpected revision or asset count. Refresh and review again.');
   await ctx.refresh();
   if(!contextIs(projectId,newRev))throw Error('Project changed after photo import. Research and review again.');
   if(!newIds.every(id=>ctx.getContext().project.assets?.some(a=>a.id===id&&a.kind==='image'&&a.source)))throw Error('Imported visual scope could not be verified; generation stopped.');
   // Import legitimately invalidates the previous fact pack. Re-resolve only
   // the already-reviewed exact entity; never trust a new fuzzy match.
   key=currentKey();status('Photos imported. Rechecking the same exact entity at the new project revision…');
   // Preserve the explicitly chosen lookup method during the authorized exact-entity recheck.
   const freshSearch=await ctx.api('/api/topic-research/search',{topic:lookupMode==='qid'?old.entity_id:old.label,...(lookupMode==='qid'?{exact_qid:true}:{}),authorized:true,project_id:projectId,revision:newRev});
   if(!contextIs(projectId,newRev)||freshSearch.project_id!==projectId||freshSearch.revision!==newRev)throw Error('Project changed during refreshed fact lookup.');
   const matches=(freshSearch.candidates||[]).filter(c=>c.entity_id===old.entity_id);
   if(matches.length!==1)throw Error('Previously reviewed entity not found uniquely after import. Research and review again.');
   const fresh=await ctx.api('/api/topic-research/resolve',{search_id:freshSearch.search_id,candidate_id:matches[0].id,project_id:projectId,revision:newRev});
   if(!contextIs(projectId,newRev)||fresh.project_id!==projectId||fresh.revision!==newRev||fresh.fact_pack?.entity_id!==old.entity_id)throw Error('Refreshed fact pack does not match the intended entity.');
   searchResult=freshSearch;pack=fresh.fact_pack;visualIds=newIds;photoState='ready';
   ui.mode.value=lookupMode;applyLookupMode();ui.topic.value=lookupMode==='qid'?old.entity_id:old.label;ui.auth.checked=true;
   renderCandidates(freshSearch,lookupMode==='qid');
   for(const radio of ui.candidates.querySelectorAll('input'))radio.checked=radio.value===matches[0].id;
   renderFacts(pack);ui.photos.checked=true;
   ui.photosLabel.textContent='Use '+newIds.length+' imported licensed photo(s) with the reviewed fact pack.';
   if(!sameReviewedFactPack(old,pack)){
    status('Photo import succeeded, but the factual source snapshot changed. Review the new values before generating. No edit has been generated.',true);
    return false;
   }
   reviewed=true;ui.review.checked=true;$('factAutoNarrate').checked=narrate;
   status('Imported '+newIds.length+' licensed photos; exact entity and all reviewed source facts are unchanged. Generating…');
   return true;
  }catch(e){
   // Assets may have been imported before a lookup failed. Never proceed on
   // a stale pack or assume an unrelated image/entity is safe.
   photoState='idle';visualIds=null;reviewed=false;ui.review.checked=false;$('factAutoNarrate').checked=false;
   status(e.message+' No edit generated. Review again before continuing.',true);return false;
  }finally{setBusy(false)}
 }
 async function generateReviewed(){
  if(ui.generate.disabled)return;
  if(ui.photos.checked&&photoState!=='ready'&&!await acquirePhotos())return;
  if(!pack||!reviewed||key!==currentKey())return;
  const photos=ui.photos.checked?visualIds:null;
  const fallback=ui.photos.checked&&photoState==='ready'&&!photos;
  if(fallback){
   // Keep the explicit fallback visible in the dialog before moving on.
   ui.photosLabel.textContent='No eligible new photos; existing matches or abstract cards.';
   ctx.notice?.('No new eligible photos. Using existing matching visuals or abstract cards.');
  }
  ui.dialog.close();modalSubmitting=true;try{await ctx.generate(pack.label,pack.id,photos)}finally{modalSubmitting=false}
 }
function open(){
 if(!currentKey()||ctx.getContext().blocked||busy)return;
 ui.dialog.showModal();renderButtons();ui.topic.focus();
}
export function factPackForGeneration(){
 if(!active())return undefined;
 if(ui.photos.checked&&!modalSubmitting){if(!ui.dialog.open)open();throw Error('Use Generate explainer in the research dialog to apply the approved photo scope.')}
 if(ui.photos.checked&&photoState!=='ready')throw Error('Approved photo scope is not ready.')
 if(!pack||!reviewed||key!==currentKey()){if(!ui.dialog.open)open();throw Error('Research and review an exact fact pack first.')}
 return pack.id;
}
export function topicResearchBusy(){return busy}
export function syncTopicResearch(){
 if(!ui)return;
 const next=currentKey();
 if(next!==key){key=next;resetResults();ui.auth.checked=false;ui.mode.value='name';applyLookupMode();ui.topic.value='';ui.photosLabel.textContent='Find licensed Wikimedia Commons photos of this selected public entity before generating. The label is sent to public image search; after import, the same entity is rechecked.';$('factAutoNarrate').checked=false;status('Enter a public topic and approve the lookup.');}
 ui.open.hidden=!active();renderButtons();
}
export function initTopicResearch(options){
 ctx=options;
 const design=$('localDesign');design.add(new Option('Fact Explainer · researched',FACT_DESIGN));
 const button=node('button','◎ Research public topic','small-btn');button.id='topicResearchButton';button.type='button';design.parentElement.after(button);
 const dialog=node('dialog');dialog.id='topicResearchDialog';
 // Static markup only. No remote scripts, images, links or arbitrary URLs.
 dialog.innerHTML='<h2>Research · Fact Explainer</h2><p class="muted">Turn an exact public entity into a factual explainer using bounded Wikidata structured statements. No project files, filenames, private text, or media are uploaded. Only the public topic is sent; no external AI is needed.</p><label for="topicResearchMode">Lookup method</label><select id="topicResearchMode"><option value="name">Public entity name</option><option value="qid">Exact Wikidata QID</option></select><label for="topicResearchQuery">Public entity, subject or exact QID</label><input id="topicResearchQuery" maxlength="160" placeholder="e.g. Saturn, Eiffel Tower, Kerala"><label class="topic-check"><input id="topicResearchAuthorize" type="checkbox"> I authorize looking up this public topic or exact QID on Wikidata. Do not enter private information.</label><button type="button" id="topicResearchSearch" class="primary">Search public facts</button><div id="topicResearchStatus" role="status"></div><div id="topicResearchCandidates"></div><button type="button" id="topicResearchResolve" disabled>Use selected entity</button><section id="topicResearchFacts" aria-label="Source facts"></section><label id="topicResearchReviewRow" class="topic-check" hidden><input id="topicResearchReview" type="checkbox"> I reviewed this exact entity and source values. Use this fact pack to generate the edit (replaces current timeline; Undo available).</label><label id="topicResearchPhotosRow" class="topic-check" hidden><input id="topicResearchPhotos" type="checkbox"><span id="topicResearchPhotosLabel">Find licensed Wikimedia Commons photos of this selected public entity before generating. The label is sent to public image search; after import, the same entity is rechecked.</span></label><label class="topic-check"><input id="factAutoNarrate" type="checkbox" disabled> Automatically narrate the generated scenes with configured local Piper (optional).</label><div class="dialog-actions"><button type="button" id="topicResearchClose">Close</button><button type="button" id="topicResearchGenerate" class="primary" disabled>Generate explainer</button></div>';
 document.body.append(dialog);
 ui={open:button,dialog,topic:$('topicResearchQuery'),mode:$('topicResearchMode'),auth:$('topicResearchAuthorize'),search:$('topicResearchSearch'),status:$('topicResearchStatus'),candidates:$('topicResearchCandidates'),resolve:$('topicResearchResolve'),facts:$('topicResearchFacts'),review:$('topicResearchReview'),reviewRow:$('topicResearchReviewRow'),photos:$('topicResearchPhotos'),photosRow:$('topicResearchPhotosRow'),photosLabel:$('topicResearchPhotosLabel'),close:$('topicResearchClose'),generate:$('topicResearchGenerate')};
 ui.open.onclick=open;ui.close.onclick=()=>dialog.close();dialog.addEventListener('cancel',e=>{if(busy)e.preventDefault()});
 ui.topic.oninput=()=>{resetResults();ui.auth.checked=false;status(inputStatus());renderButtons()};
 ui.mode.onchange=()=>{resetResults();ui.auth.checked=false;ui.topic.value='';applyLookupMode();status(inputStatus());renderButtons()};
 ui.auth.onchange=renderButtons;ui.search.onclick=()=>void lookup();ui.resolve.onclick=()=>void resolve();
 ui.topic.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();void lookup()}};
 ui.review.onchange=()=>{reviewed=ui.review.checked;renderButtons()};
 ui.generate.onclick=()=>void generateReviewed();
 for(const id of ['provider','localDesign'])$(id).addEventListener('change',()=>{syncTopicResearch();if(!active()&&dialog.open&&!busy)dialog.close()});
 syncTopicResearch();
}
