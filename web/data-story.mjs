// Reviewed local structured comparisons. No lookup, network, model or source
// media discovery: values, attribution and optional row illustrations are reviewed locally.
import {createDataStoryImageWidget} from "./data-story-images.mjs";
export const DATA_STORY_DESIGN='data_story';
export const MAX_DATA_STORY_IMPORT_BYTES=16*1024;
const INVALID_TEXT=/[\p{Cc}\p{Cf}]/u;
const PUBLIC_DNS=/^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+(?:[a-z]{2,63}|xn--[a-z0-9-]{1,59})$/i;
const INVALID_TLDS=new Set(['localhost','local','internal','test','invalid','example','onion','lan','home','corp']);
const $=id=>document.getElementById(id);
const node=(tag,text='',cls='')=>{const e=document.createElement(tag);if(text)e.textContent=text;if(cls)e.className=cls;return e};
function plain(value,max,label,optional=false){
 if(value==null&&optional)return undefined;
 if(typeof value!=='string'||INVALID_TEXT.test(value))throw Error(label+' must be plain text (no control or formatting characters).');
 const s=value.trim();
 if(!s&&optional)return undefined;
 if(!s||[...s].length>max)throw Error(label+' must be 1–'+max+' characters.');
 return s;
}
function keysOnly(value,keys,label){
 if(!value||typeof value!=='object'||Array.isArray(value)||Object.keys(value).some(k=>!keys.includes(k)))throw Error(label+' has unsupported fields or is not an object.');
}
export function publicDataSourceUrl(value){
 if(value==null)return undefined;
 if(typeof value!=='string'||INVALID_TEXT.test(value))throw Error('Source URL must be plain text.');
 const text=value.trim();
 if(!text)return undefined;
 if(text.length>512||!/^https:\/\/[!-~]+$/.test(text)||text.includes('\\'))throw Error('Source URL must be a public HTTPS URL (up to 512 ASCII characters).');
 const authority=text.slice(8).split(/[/?#]/)[0],host=authority.toLowerCase();
 if(!PUBLIC_DNS.test(host)||INVALID_TLDS.has(host.split('.').at(-1))||host.length>253)throw Error('Source URL must use a public DNS hostname without a port or credentials.');
 try{
  const u=new URL(text);
  if(u.protocol!=='https:'||u.username||u.password||u.port||u.hostname!==host)throw Error();
 }catch{throw Error('Source URL must be a valid public HTTPS URL.');}
 return text;
}
function amount(value,unit){
 if(typeof value!=='number'||!Number.isFinite(value)||value<0||value>1e9||Math.abs(value*100-Math.round(value*100))>0.0001||(unit==='%'&&value>100))throw Error('Each value must be numeric, 0–1 billion, at most two decimals (percentages 0–100).');
 return Object.is(value,-0)?0:value;
}
export function validateDataStory(input){
 keysOnly(input,['title','metric','unit','as_of','rows'],'Data Story');
 const title=plain(input.title,42,'Story title'),metric=plain(input.metric,42,'Common metric'),unit=plain(input.unit,12,'Common unit'),as_of=plain(input.as_of,40,'As of',true);
 if(!Array.isArray(input.rows)||input.rows.length<2||input.rows.length>4)throw Error('Data Story needs two to four comparison rows.');
 const labels=new Set(),rows=input.rows.map((row,i)=>{
  keysOnly(row,['label','value','source_title','source_url'],'Row '+(i+1));
  const label=plain(row.label,20,'Row '+(i+1)+' label'),normalized=label.toLowerCase();
  if(labels.has(normalized))throw Error('Row labels must be distinct.');
  labels.add(normalized);
  const value=amount(row.value,unit),source_title=plain(row.source_title,60,'Row '+(i+1)+' source title'),source_url=publicDataSourceUrl(row.source_url);
  return {label,value,source_title,...(source_url?{source_url}:{})};
 });
 return {title,metric,unit,...(as_of?{as_of}:{}),rows};
}
export function reviewedDataStoryPayload(data,approval,context){
 const story=validateDataStory(data);
 if(!context?.projectId||!Number.isInteger(context.revision)||context.revision<0||!approval||approval.projectId!==context.projectId||approval.revision!==context.revision||approval.fingerprint!==JSON.stringify(story))
  throw Error('Review these exact values and sources for the current project revision first.');
 return {data_story:story,data_story_confirmed:true,data_story_project_id:context.projectId,data_story_revision:context.revision};
}
export function dataStoryApproval(data,context){
 if(!context?.projectId||!Number.isInteger(context.revision)||context.revision<0)throw Error('No active project revision.');
 return {projectId:context.projectId,revision:context.revision,fingerprint:JSON.stringify(validateDataStory(data))};
}
export function syntheticDataStory(){
 return {title:'Fictional workshop output',metric:'Sample units completed',unit:'units',as_of:'Synthetic demo only',rows:[
  {label:'Workshop A',value:120,source_title:'Original synthetic example'},
  {label:'Workshop B',value:86.5,source_title:'Original synthetic example'},
  {label:'Workshop C',value:154.25,source_title:'Original synthetic example'}
 ]};
}
let ctx,ui,images,approval=null,projectKey='',revisionKey=null,loading=false,importSerial=0,lastActive=false,importError='';
export function dataStoryActive(){return $('provider')?.value==='local'&&$('localDesign')?.value===DATA_STORY_DESIGN;}
export function dataStoryBusy(){return loading}
function currentContext(){const c=ctx.getContext();return {projectId:c.projectId,revision:c.project?.revision,assets:c.project?.assets||[]}}
function status(text,error=false){ui.status.textContent=text;ui.status.classList.toggle('data-story-error',error)}
function invalidate(){approval=null;ui.review.checked=false;ui.narrate.checked=false;}
function blank(){return {title:'',metric:'',unit:'',as_of:'',rows:[{label:'',value:'',source_title:'',source_url:''},{label:'',value:'',source_title:'',source_url:''}]}}
function formData(){
 const rows=[...ui.rows.querySelectorAll('.data-story-row')].map((row,i)=>{
  const value=row.querySelector('.data-row-value').value.trim();
  if(!/^(?:0|[1-9]\d*)(?:\.\d{1,2})?$/.test(value))throw Error('Row '+(i+1)+': enter a nonnegative number with at most two decimal places.');
  return {label:row.querySelector('.data-row-label').value,value:Number(value),source_title:row.querySelector('.data-row-source-title').value,source_url:row.querySelector('.data-row-source-url').value};
 });
 return validateDataStory({title:ui.title.value,metric:ui.metric.value,unit:ui.unit.value,as_of:ui.asOf.value,rows});
}
function inputField(parent,label,cls,max,placeholder,type='text'){
 const holder=node('label',label,'data-story-field'),input=node('input','',cls);
 input.type=type;input.maxLength=max;input.placeholder=placeholder;input.autocomplete='off';
 holder.append(input);parent.append(holder);return input;
}
function addRow(row={}){
 const card=node('section','','data-story-row'),top=node('div','','data-row-heading'),heading=node('strong','Comparison row'),remove=node('button','Remove','small-btn data-row-remove');
 remove.type='button';top.append(heading,remove);card.append(top);
 const fields=node('div','','data-story-fields');card.append(fields);
 const label=inputField(fields,'Label','data-row-label',20,'Name'),value=inputField(fields,'Value','data-row-value',14,'0.00');
 value.inputMode='decimal';
 const sourceTitle=inputField(fields,'Source title','data-row-source-title',60,'Report or supplied dataset'),sourceUrl=inputField(fields,'Source URL (optional)','data-row-source-url',512,'https://…');
 sourceUrl.inputMode='url';sourceUrl.spellcheck=false;
 label.value=row.label??'';value.value=String(row.value??'');sourceTitle.value=row.source_title??'';sourceUrl.value=row.source_url??'';
 remove.onclick=()=>{if(ui.rows.children.length<=2)return;card.remove();edited()};
 for(const e of [label,value,sourceTitle,sourceUrl])e.addEventListener('input',edited);
 ui.rows.append(card);
}
function renderDraft(draft){
 ui.title.value=draft.title;ui.metric.value=draft.metric;ui.unit.value=draft.unit;ui.asOf.value=draft.as_of??'';
 ui.rows.replaceChildren();for(const row of draft.rows)addRow(row);
 invalidate();images?.reset();
}
function updateReview(){
 let story=null,error='';
 try{story=formData()}catch(e){error=e.message}
 ui.summary.replaceChildren();
 if(story){
  ui.summary.append(node('p',story.title+' · '+story.metric+(story.as_of?' · As of: '+story.as_of:''),'data-story-summary-title'));
  const list=node('ul');
  for(const row of story.rows){
   const entry=node('li');
   entry.append(node('strong',row.label+' — '+String(row.value)+' '+story.unit),node('small','Source supplied: '+row.source_title+(row.source_url?' · '+row.source_url:'')));
   list.append(entry);
  }
  ui.summary.append(list);
  status('Review the exact common metric, unit, values and supplied sources. No sources are fetched or independently verified.');
 }else status(error||'Fill two to four comparison rows.',true);
 if(importError)status(importError,true);
 const c=ctx.getContext(),wide=c.project?.width>c.project?.height;
 ui.orientation.hidden=!wide;
 if(wide)invalidate();
 const blocked=!!c.blocked||loading||!dataStoryActive();
 if(images.sync(story,currentContext(),blocked||wide||!c.project))invalidate();
 const matching=story&&images.ready()&&approval&&approval.projectId===c.projectId&&approval.revision===c.project?.revision&&approval.fingerprint===JSON.stringify(story)&&ui.review.checked;
 ui.open.disabled=blocked||!c.project;
 ui.review.disabled=blocked||!story||wide||!c.project;
 ui.generate.disabled=blocked||!matching||wide||!c.project;
 ui.add.disabled=blocked||ui.rows.children.length>=4;
 ui.sample.disabled=blocked;ui.import.disabled=blocked;ui.close.disabled=loading;
 for(const [i,row] of [...ui.rows.children].entries()){
  row.querySelector('.data-row-heading strong').textContent='Comparison row '+(i+1);
  row.querySelector('.data-row-remove').disabled=blocked||ui.rows.children.length<=2;
  for(const el of row.querySelectorAll('input'))el.disabled=blocked;
 }
 for(const el of [ui.title,ui.metric,ui.unit,ui.asOf])el.disabled=blocked;
 ui.open.textContent=matching?'✓ Reviewed Data Story':'◈ Review comparison data';
 if(dataStoryActive()&&(!matching||wide||blocked||!c.project))$('run').disabled=true;
 return matching&&!wide;
}
function edited(){importError='';invalidate();images.reset();ctx.changed();syncDataStory();}
export function dataStoryPayload(){
 if(!dataStoryActive())return null;
 const c=ctx.getContext();
 if(c.project?.width>c.project?.height)throw Error('Data Story requires a portrait project.');
 const story=formData(),context=currentContext();
 return {...reviewedDataStoryPayload(story,ui.review.checked?approval:null,context),...images.payload(story,context)};
}
export function syncDataStory(){
 if(!ui)return;
 const c=ctx.getContext(),nextKey=c.projectId||'',nextRev=c.project?.revision;
 if(nextKey!==projectKey){
  projectKey=nextKey;revisionKey=nextRev;importSerial++;importError='';
  let draft=blank();try{if(c.project?.data_story){draft=validateDataStory(c.project.data_story);$('provider').value='local';$('localDesign').disabled=false;$('localDesign').value=DATA_STORY_DESIGN}}catch{}
  renderDraft(draft);
 }else if(nextRev!==revisionKey){revisionKey=nextRev;importSerial++;importError='';invalidate();images.reset();}
 const active=dataStoryActive();
 const share=$('shareLabels');if(share){share.disabled=active;if(active)share.checked=false;}
 // Ignore unreviewed scopes for this local story, and bypass the generic
 // AI refinement of an existing reviewed snapshot. Manual edits and Undo stay.
 if(active){
  const skillShare=$('skillsShare');if(skillShare){skillShare.checked=false;skillShare.parentElement.hidden=true;}
  for(const id of ['skillsButton','audioRolesButton','findWebMedia','youtubeReferenceSearch']){const button=$(id);if(button)button.disabled=true;}
 }
 const refine=$('refine');
 if(refine){
  if(c.project?.data_story){refine.disabled=true;refine.title='Reviewed Data Story: edit clips manually or review and generate updated data.';}
  else refine.title='Revise this timeline without replacing it';
 }
 if(active!==lastActive){lastActive=active;invalidate();images.reset();if(!active&&ui.dialog.open&&!loading)ui.dialog.close();}
 ui.open.hidden=!active;
 updateReview();
}
function open(){
 if(!dataStoryActive()||ctx.getContext().blocked||!ctx.getContext().project||loading)return;
 syncDataStory();if(!ui.dialog.open)ui.dialog.showModal();
 ui.title.focus();
}
async function importLocal(){
 const file=ui.import.files?.[0];ui.import.value='';
 if(!file||loading||!dataStoryActive())return;
 if(file.size>MAX_DATA_STORY_IMPORT_BYTES){importError='JSON file must be no larger than 16 KiB.';invalidate();images.reset();ctx.changed();syncDataStory();return;}
 const serial=++importSerial,before=currentContext();
 loading=true;importError='';invalidate();images.reset();ctx.changed();
 try{
  const text=await file.text(),after=currentContext();
  if(serial!==importSerial||before.projectId!==after.projectId||before.revision!==after.revision||!dataStoryActive())throw Error('Project changed during import. Import again.');
  renderDraft(validateDataStory(JSON.parse(text)));
 }catch(e){importError='Could not import JSON: '+e.message;}
 finally{loading=false;ctx.changed();syncDataStory();}
}
export function initDataStory(options){
 ctx=options;const design=$('localDesign');design.add(new Option('Data Story · reviewed comparison',DATA_STORY_DESIGN));
 const button=node('button','◈ Review comparison data','small-btn');button.id='dataStoryButton';button.type='button';design.parentElement.after(button);
 const dialog=node('dialog');dialog.id='dataStoryDialog';
 // Fixed markup only. Draft fields, rows, source labels and URLs use textContent.
 dialog.innerHTML='<h2>Data Story · reviewed comparison</h2><p class="muted">Build an editable portrait comparison from your own reviewed data. Enter one common metric and unit, then 2–4 exact values. The cited sources are supplied by you, not fetched or independently verified. No network, model, or external AI is used. Source URLs are optional and are stored with the edit and export credits; never paste private or authenticated URLs, tokens, or secrets.</p><p id="dataStoryOrientation" class="data-story-error" hidden>Data Story requires a portrait project. Open or create one before generating.</p><div class="data-story-fields"><label class="data-story-field">Story title<input id="dataStoryTitle" maxlength="42" autocomplete="off" placeholder="e.g. Compare on-road prices"></label><label class="data-story-field">Common metric<input id="dataStoryMetric" maxlength="42" autocomplete="off" placeholder="e.g. On-road price"></label><label class="data-story-field">Common unit<input id="dataStoryUnit" maxlength="12" autocomplete="off" placeholder="e.g. INR"></label><label class="data-story-field">As of (optional)<input id="dataStoryAsOf" maxlength="40" autocomplete="off" placeholder="e.g. 27 Dec 2026"></label></div><div id="dataStoryRows"></div><div class="data-story-actions"><button id="dataStoryAdd" type="button">＋ Comparison row</button><button id="dataStorySample" type="button">Load synthetic example</button><label class="small-btn data-story-file">Import local JSON<input id="dataStoryImport" type="file" accept=".json,application/json"></label></div><p class="muted">Tip: prefer 45–60 seconds for three or four rows, especially with narration. Short edits can be rejected to preserve reading time.</p><div id="dataStoryStatus" role="status"></div><section id="dataStorySummary" aria-label="Exact data to be generated"></section><div id="dataStoryImages"></div><label class="topic-check"><input type="checkbox" id="dataStoryReview"> I reviewed these exact values and sources. All rows use the same metric, unit and comparable basis. Generate a portrait Data Story, replacing the current timeline (Undo available).</label><label class="topic-check"><input type="checkbox" id="dataAutoNarrate" disabled> Automatically narrate the exact supplied data with configured local Piper (optional).</label><div class="dialog-actions"><button type="button" id="dataStoryClose">Close</button><button type="button" id="dataStoryGenerate" class="primary" disabled>Generate Data Story</button></div>';
 document.body.append(dialog);
 ui={open:button,dialog,title:$('dataStoryTitle'),metric:$('dataStoryMetric'),unit:$('dataStoryUnit'),asOf:$('dataStoryAsOf'),rows:$('dataStoryRows'),add:$('dataStoryAdd'),sample:$('dataStorySample'),import:$('dataStoryImport'),status:$('dataStoryStatus'),summary:$('dataStorySummary'),orientation:$('dataStoryOrientation'),review:$('dataStoryReview'),narrate:$('dataAutoNarrate'),generate:$('dataStoryGenerate'),close:$('dataStoryClose')};
 images=createDataStoryImageWidget($('dataStoryImages'),{onChange:()=>{invalidate();ctx.changed();syncDataStory()},onReview:()=>{ui.narrate.checked=false;ctx.changed();syncDataStory()}});
 renderDraft(blank());
 button.onclick=open;ui.close.onclick=()=>dialog.close();dialog.addEventListener('cancel',e=>{if(loading)e.preventDefault()});
 for(const el of [ui.title,ui.metric,ui.unit,ui.asOf])el.addEventListener('input',edited);
 ui.add.onclick=()=>{if(ui.rows.children.length<4){addRow();edited()}};
 ui.sample.onclick=()=>{renderDraft(syntheticDataStory());edited()};
 ui.import.onchange=()=>void importLocal();
 ui.review.onchange=()=>{try{approval=ui.review.checked?dataStoryApproval(formData(),currentContext()):null;if(!approval)ui.narrate.checked=false}catch(e){invalidate();status(e.message,true)}ctx.changed();syncDataStory()};
 ui.generate.onclick=async()=>{if(ui.generate.disabled)return;try{const payload=dataStoryPayload();dialog.close();await ctx.generate(payload.data_story.title)}catch(e){status(e.message,true)}};
 for(const id of ['provider','localDesign'])$(id).addEventListener('change',()=>{syncDataStory();ctx.changed()});
 syncDataStory();
}
