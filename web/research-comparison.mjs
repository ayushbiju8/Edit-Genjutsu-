// Reviewed exact Wikidata quantities, then local native generation.
// No name guessing, fallback/retries, model input or arbitrary source URL.
import {validExactQid} from './topic-research.mjs';
export const COMPARISON_DESIGN='research_comparison';
const $=id=>document.getElementById(id);
const el=(tag,text='',cls='')=>{const e=document.createElement(tag);e.textContent=text;if(cls)e.className=cls;return e};
const safe=(v,max=512)=>typeof v==='string'&&v.trim()===v&&v.length>0&&[...v].length<=max&&!/[\p{Cc}\p{Cf}]/u.test(v);
const PROPERTY_UNITS={P2048:['m','cm','mm'],P2044:['m','km'],P2046:['km²','m²','ha'],P2043:['m','cm','mm','km'],P2049:['m','cm','mm'],P2067:['kg','g']};
export function exactComparisonIds(values){
 if(!Array.isArray(values)||values.some(v=>typeof v!=='string'))throw Error('Enter exact Wikidata QIDs.');
 const ids=values.map(v=>v.trim());
 if(ids.length<2||ids.length>4||ids.some(v=>!validExactQid(v))||new Set(ids).size!==ids.length)throw Error('Enter 2–4 distinct exact Wikidata QIDs (uppercase Q, no leading zero).');
 return ids;
}
function contextKey(c){return JSON.stringify([c?.projectId,c?.revision]);}
function scopeValid(c){return safe(c?.projectId,128)&&Number.isSafeInteger(c.revision)&&c.revision>=0;}
function hundredths(v){
 if(typeof v!=='string'||!/^\d{1,15}(?:\.\d{1,8})?$/.test(v))return null;
 const [w,f='']=v.split('.'),d=f.replace(/0+$/,'');if(d.length>2)return null;
 const n=BigInt(w)*100n+BigInt(d.padEnd(2,'0'));return n<=100000000000n?Number(n):null;
}
export function safeComparisonSource(entity){return typeof entity==='string'&&/^Q[1-9]\d{0,11}$/.test(entity)?'https://www.wikidata.org/wiki/'+entity:null;}
export function validateComparisonReview(result,ids,context){
 const exact=exactComparisonIds(ids);
 if(!scopeValid(context)||result?.project_id!==context.projectId||result?.revision!==context.revision||!safe(result.review_id,256)||!safe(result.disclosure,256)||!Array.isArray(result.comparisons)||!result.comparisons.length||result.comparisons.length>6)throw Error('No current reviewed comparison available. Research again.');
 const properties=new Set();
 for(const c of result.comparisons){
  if(!c||!Object.hasOwn(PROPERTY_UNITS,c.property_id)||properties.has(c.property_id)||!safe(c.metric,64)||!PROPERTY_UNITS[c.property_id].includes(c.unit)||!Array.isArray(c.rows)||c.rows.length!==exact.length)throw Error('Unexpected comparison property or unit. Research again.');
  properties.add(c.property_id);const seen=new Set();
  for(const row of c.rows){
   const p=row?.source,f=p?.facts?.[0],qid=p?.entity_id;
   if(!p||!exact.includes(qid)||seen.has(qid)||!safe(p.label,128)||!Number.isSafeInteger(p.entity_revision)||p.entity_revision<1||!Array.isArray(p.facts)||p.facts.length!==1||!f||f.property_id!==c.property_id||f.unit!==c.unit||!safe(f.statement_id,128)||!f.statement_id.toUpperCase().startsWith(qid+'$')||!Number.isSafeInteger(row.hundredths)||row.hundredths!==hundredths(f.value))throw Error('Returned comparison does not match exact requested quantities.');
   seen.add(qid);
  }
 }
 return result;
}
function signature(result,property,ids,context){
 validateComparisonReview(result,ids,context);const choice=result.comparisons.find(c=>c.property_id===property);
 if(!choice)throw Error('Choose a common property before reviewing.');
 return JSON.stringify([contextKey(context),ids,result.review_id,result.disclosure,choice]);
}
export function approveResearchComparison(result,property,ids,context){return Object.freeze({fingerprint:signature(result,property,ids,context)});}
export function reviewedResearchComparisonPayload(result,property,ids,approval,context){
 if(!approval||approval.fingerprint!==signature(result,property,ids,context))throw Error('Review the exact common metric and source entries for this project revision.');
 return {research_comparison_review_id:result.review_id,research_comparison_property_id:property,research_comparison_confirmed:true,research_comparison_project_id:context.projectId,research_comparison_revision:context.revision};
}
let ctx,ui,result=null,approval=null,busy=false,projectKey='',revisionKey=null,lastActive=false,serial=0;
export function researchComparisonActive(){return $('provider')?.value==='local'&&$('localDesign')?.value===COMPARISON_DESIGN;}
export function researchComparisonBusy(){return busy;}
function current(){const c=ctx.getContext();return {projectId:c.projectId,revision:c.project?.revision};}
function ids(){return exactComparisonIds([...ui.ids.querySelectorAll('input')].map(e=>e.value));}
function property(){return ui.properties.querySelector('input:checked')?.value||'';}
function invalidate(){approval=null;ui.review.checked=false;ui.narrate.checked=false;}
function status(text,error=false){ui.status.textContent=text;ui.status.classList.toggle('topic-error',error);}
function reset(){result=null;invalidate();ui.auth.checked=false;ui.properties.replaceChildren();ui.details.replaceChildren();ui.reviewRow.hidden=true;}
function edited(){serial++;reset();status('Enter exact public QIDs, then authorize one lookup.');ctx.changed();syncResearchComparison();}
function addRow(){
 const label=el('label','Exact item QID ','comparison-id-row'),input=el('input'),remove=el('button','Remove','small-btn');
 input.className='comparison-qid';input.maxLength=13;input.placeholder='Q243';input.autocomplete='off';remove.type='button';remove.onclick=()=>{if(ui.ids.children.length>2){label.remove();edited()}};
 input.oninput=edited;label.append(input,remove);ui.ids.append(label);
}
function showChoice(){
 invalidate();ui.details.replaceChildren();const choice=result?.comparisons.find(c=>c.property_id===property());ui.reviewRow.hidden=!choice;if(!choice)return;
 ui.details.append(el('h3',choice.metric+' · '+choice.unit),el('p',result.disclosure,'muted'));
 for(const row of choice.rows){
  const p=row.source,f=p.facts[0],article=el('article','','comparison-source');
  article.append(el('strong',p.label+' · '+p.entity_id),el('b',f.value+' '+f.unit),el('small','Property '+f.property_id+' · source revision '+p.entity_revision),el('small','Statement '+f.statement_id),el('small',String(f.reference_count??0)+' listed reference(s); not independent verification.'));
  const url=safeComparisonSource(p.entity_id);if(url){const link=el('a','Wikidata entity');link.href=url;link.target='_blank';link.rel='noopener noreferrer';article.append(link);}
  ui.details.append(article);
 }
 status('Review each source entry and common basis. No unit conversion, rounding or inferred facts.');
}
function showResult(){
 ui.properties.replaceChildren();
 for(const c of result.comparisons){
  const row=el('label','','topic-candidate'),radio=el('input');radio.type='radio';radio.name='comparison-property';radio.value=c.property_id;
  radio.onchange=()=>{showChoice();ctx.changed();syncResearchComparison()};
  row.append(radio,el('span',c.metric+' · '+c.unit+' ('+c.property_id+')'));ui.properties.append(row);
 }
}
async function research(){
 const c=ctx.getContext();if(busy||c.blocked||!researchComparisonActive()||!ui.auth.checked||!c.project||c.project.width>c.project.height)return;
 let selected;try{selected=ids()}catch(e){status(e.message,true);return;}
 const before=current(),requestSerial=++serial;reset();busy=true;ctx.changed();status('Reading only the exact public Wikidata QIDs…');
 try{
  const response=await ctx.api('/api/research-comparison/research',{entity_ids:selected,authorized:true,project_id:before.projectId,revision:before.revision});
  if(serial!==requestSerial||contextKey(before)!==contextKey(current())||!researchComparisonActive())throw Error('Project or selection changed. Research again.');
  result=validateComparisonReview(response,selected,before);showResult();status('Choose a common property. Then review the exact source entries and explicitly confirm.');
 }catch(e){result=null;status(String(e.message||e),true)}
 finally{busy=false;ctx.changed();syncResearchComparison();}
}
export function researchComparisonPayload(){
 if(!researchComparisonActive())return null;
 const c=ctx.getContext();if(c.project?.width>c.project?.height)throw Error('Research Comparison requires a portrait project.');
 return reviewedResearchComparisonPayload(result,property(),ids(),ui.review.checked?approval:null,current());
}
export function researchComparisonTitle(){return result?.comparisons.find(c=>c.property_id===property())?.metric||'Reviewed Wikidata comparison';}
export function syncResearchComparison(){
 if(!ui)return;
 const c=ctx.getContext(),wide=c.project?.width>c.project?.height;
 if(c.projectId!==projectKey){projectKey=c.projectId;revisionKey=c.project?.revision;serial++;reset();ui.ids.replaceChildren();addRow();addRow();status('Enter exact Wikidata QIDs to research.');if(c.project?.research_comparison){$('provider').value='local';$('localDesign').disabled=false;$('localDesign').value=COMPARISON_DESIGN;}}
 else if(c.project?.revision!==revisionKey){revisionKey=c.project?.revision;serial++;reset();status('Project revision changed. Authorize a fresh lookup and review.');}
 const now=researchComparisonActive();if(now!==lastActive){lastActive=now;serial++;reset();if(!now&&ui.dialog.open&&!busy)ui.dialog.close();}
 const blocked=!!c.blocked||busy||!now,hasProject=!!c.project;let valid=false,ready=false;
 try{ids();valid=true;ready=!!researchComparisonPayload()}catch{}
 ui.open.hidden=!now;ui.open.disabled=blocked||!hasProject;ui.orientation.hidden=!wide;
 if(wide){invalidate();ready=false;}
 ui.add.disabled=blocked||ui.ids.children.length>=4;
 for(const row of ui.ids.children){row.querySelector('input').disabled=blocked;row.querySelector('button').disabled=blocked||ui.ids.children.length<=2;}
 ui.auth.disabled=blocked||!valid||wide||!hasProject;ui.lookup.disabled=ui.auth.disabled||!ui.auth.checked;
 ui.close.disabled=busy;for(const radio of ui.properties.querySelectorAll('input'))radio.disabled=blocked;
 ui.review.disabled=blocked||!result||!property()||wide;ui.generate.disabled=blocked||!ready||wide||!hasProject;
 if(now){
  const share=$('shareLabels');if(share){share.disabled=true;share.checked=false;}
  const skills=$('skillsShare');if(skills){skills.checked=false;skills.parentElement.hidden=true;}
  for(const id of ['skillsButton','audioRolesButton','findWebMedia','youtubeReferenceSearch'])if($(id))$(id).disabled=true;
  if(ui.generate.disabled)$('run').disabled=true;
 }
 if(c.project?.research_comparison&&$('refine')){$('refine').disabled=true;$('refine').title='Reviewed Research Comparison: edit clips manually or research and review again.';}
 ui.open.textContent=ready?'✓ Reviewed comparison':'◎ Research comparison';
}
export function initResearchComparison(options){
 ctx=options;const design=$('localDesign');design.add(new Option('Research Comparison · Wikidata',COMPARISON_DESIGN));
 const open=el('button','◎ Research comparison','small-btn');open.id='researchComparisonButton';open.type='button';design.parentElement.after(open);
 const dialog=el('dialog');dialog.id='researchComparisonDialog';
 dialog.innerHTML='<h2>Research Comparison · Wikidata</h2><p class="muted">Compare 2–4 exact public Wikidata items on one supported quantity with the same unit. This sends only the exact QIDs to public Wikidata after authorization. No private media, names guessed by AI, or automatic fallback. Source entries are not independently verified.</p><p id="comparisonOrientation" class="topic-error" hidden>Use a portrait project for Research Comparison.</p><div id="comparisonIds"></div><button id="comparisonAdd" type="button">＋ Item QID</button><label class="topic-check"><input id="comparisonAuthorize" type="checkbox"> I authorize one lookup of these exact public QIDs.</label><button id="comparisonLookup" type="button">Look up exact QIDs</button><p id="comparisonStatus" role="status"></p><div id="comparisonProperties" aria-label="Choose common property"></div><div id="comparisonDetails"></div><label id="comparisonReviewRow" class="topic-check" hidden><input id="comparisonReview" type="checkbox"> I reviewed these exact source entries, property and unit, and confirm a comparable basis. Replace the timeline with this local comparison (Undo available).</label><p class="muted">Choose 45–60 seconds for three or four rows and narration. Short edits can be rejected to preserve reading time.</p><label class="topic-check"><input id="comparisonAutoNarrate" type="checkbox" disabled> Narrate the reviewed native scene scripts with configured local Piper.</label><div class="dialog-actions"><button id="comparisonClose" type="button">Close</button><button id="comparisonGenerate" class="primary" type="button" disabled>Generate comparison</button></div>';
 document.body.append(dialog);ui={open,dialog,ids:$('comparisonIds'),add:$('comparisonAdd'),auth:$('comparisonAuthorize'),lookup:$('comparisonLookup'),status:$('comparisonStatus'),properties:$('comparisonProperties'),details:$('comparisonDetails'),reviewRow:$('comparisonReviewRow'),review:$('comparisonReview'),narrate:$('comparisonAutoNarrate'),orientation:$('comparisonOrientation'),close:$('comparisonClose'),generate:$('comparisonGenerate')};
 addRow();addRow();open.onclick=()=>{syncResearchComparison();if(!open.disabled&&!dialog.open){dialog.showModal();ui.ids.querySelector('input').focus()}};
 ui.close.onclick=()=>dialog.close();dialog.addEventListener('cancel',e=>{if(busy)e.preventDefault()});
 ui.add.onclick=()=>{if(ui.ids.children.length<4){addRow();edited()}};
 ui.auth.onchange=()=>{ctx.changed();syncResearchComparison()};ui.lookup.onclick=()=>void research();
 ui.review.onchange=()=>{try{approval=ui.review.checked?approveResearchComparison(result,property(),ids(),current()):null;if(!approval)ui.narrate.checked=false}catch(e){invalidate();status(e.message,true)}ctx.changed();syncResearchComparison()};
 ui.generate.onclick=async()=>{if(ui.generate.disabled)return;try{researchComparisonPayload();dialog.close();await ctx.generate(researchComparisonTitle());}catch(e){status(e.message,true)}};
 for(const id of ['provider','localDesign'])$(id).addEventListener('change',()=>{syncResearchComparison();ctx.changed()});
 syncResearchComparison();
}
