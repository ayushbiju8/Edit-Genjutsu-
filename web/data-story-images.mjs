// An optional explicit association between exact reviewed Data Story rows and
// existing project images. No external URL, lookup, automatic selection or AI.
const UUID=/^[a-f0-9]{32}$/;
const SAFE_EXT='(?:png|jpg|jpeg|webp)';
const plain=s=>typeof s==='string'&&s.length>0&&s.length<=512&&!/[\p{Cc}\p{Cf}]/u.test(s);
const sourceLabel=a=>a.source?'Imported licensed image · '+a.source.license+' · '+a.source.author:'Local upload · rights supplied by you';

export function eligibleDataStoryImages(assets){
 if(!Array.isArray(assets))return [];
 const counts=new Map();
 for(const a of assets)if(a&&typeof a.id==='string')counts.set(a.id,(counts.get(a.id)||0)+1);
 return assets.filter(a=>a&&a.kind==='image'&&typeof a.id==='string'&&UUID.test(a.id)&&counts.get(a.id)===1&&
  typeof a.url==='string'&&new RegExp('^/media/'+a.id+'\\.'+SAFE_EXT+'$').test(a.url)&&plain(a.name)&&!a.efhub_capture&&!a.voiceover&&
  (!a.source||['source_id','title','author','page','license','license_url'].every(k=>plain(a.source[k]))));
}
export function validateDataStoryImages(story,mapping,context){
 if(!Array.isArray(story?.rows)||story.rows.length<2||story.rows.length>4||typeof context?.projectId!=='string'||!context.projectId||!Number.isSafeInteger(context.revision)||context.revision<0)throw Error('Complete a valid comparison for the current project revision.');
 if(!Array.isArray(mapping)||mapping.length>story.rows.length)throw Error('Too many image selections.');
 const allowed=new Set(eligibleDataStoryImages(context.assets).map(a=>a.id)),rows=new Set(),images=new Set();
 return mapping.map(m=>{
  if(!m||typeof m!=='object'||Array.isArray(m)||Object.keys(m).length!==2||!Object.hasOwn(m,'row_index')||!Object.hasOwn(m,'asset_id')||!Number.isInteger(m.row_index)||m.row_index<0||m.row_index>=story.rows.length||rows.has(m.row_index))throw Error('Choose at most one image for each row.');
  if(typeof m.asset_id!=='string'||!allowed.has(m.asset_id)||images.has(m.asset_id))throw Error('Choose a distinct eligible current-project image for each illustrated row.');
  rows.add(m.row_index);images.add(m.asset_id);return {row_index:m.row_index,asset_id:m.asset_id};
 }).sort((a,b)=>a.row_index-b.row_index);
}
function fingerprint(story,mapping,context){
 const selected=validateDataStoryImages(story,mapping,context),byId=new Map(eligibleDataStoryImages(context.assets).map(a=>[a.id,a]));
 const assets=selected.map(m=>{const a=byId.get(m.asset_id);return {id:a.id,name:a.name,url:a.url,source:a.source||null}});
 return JSON.stringify({story,selected,assets,projectId:context.projectId,revision:context.revision});
}
export function approveDataStoryImages(story,mapping,context){return Object.freeze({fingerprint:fingerprint(story,mapping,context)});}
export function reviewedDataStoryImagesPayload(story,mapping,approval,context){
 const selected=validateDataStoryImages(story,mapping,context);
 if(!selected.length)return {};
 if(!approval||approval.fingerprint!==fingerprint(story,selected,context))throw Error('Review the exact selected row images and usage rights for this project revision.');
 return {data_story_images:selected,data_story_images_confirmed:true};
}
const el=(tag,text='',cls='')=>{const e=document.createElement(tag);e.textContent=text;if(cls)e.className=cls;return e};
export function createDataStoryImageWidget(host,{onChange,onReview}){
 const box=el('fieldset','','data-story-image-widget'),legend=el('legend','Optional row illustrations'),note=el('p','Choose existing images you have permission to use that actually depict each row. They illustrate the comparison, not verify the facts. Unselected rows keep the native data graphics.','muted'),body=el('div','','data-story-image-rows'),review=el('input'),label=el('label','','topic-check'),status=el('p');
 review.type='checkbox';review.id='dataStoryImagesReview';status.id='dataStoryImagesStatus';status.setAttribute('role','status');
 label.append(review,el('span',' I reviewed each exact row/image association and have permission to use these images.'));
 box.append(legend,note,body,label,status);host.append(box);
 let story=null,context=null,assets=[],mapping=[],approval=null,scope='',inventory='',blocked=true;
 function invalidate(){approval=null;review.checked=false;}
 function reset(){scope='';inventory='';mapping=[];invalidate();body.replaceChildren();}
 function refresh(){
  for(const card of body.children){
   const select=card.querySelector('select'),index=Number(select.dataset.rowIndex),a=assets.find(x=>x.id===select.value),thumb=card.querySelector('img');
   select.disabled=blocked||!assets.length;
   for(const opt of select.options)opt.disabled=!!opt.value&&mapping.some(m=>m.asset_id===opt.value&&m.row_index!==index);
   card.querySelector('small').textContent=a?sourceLabel(a):'Native graphic only';
   if(a&&thumb.getAttribute('src')!==a.url){thumb.alt='Selected illustration: '+a.name;thumb.hidden=false;thumb.src=a.url;}
   else if(!a){thumb.removeAttribute('src');thumb.alt='';thumb.hidden=true;}
  }
  review.disabled=blocked||!mapping.length;
  if(!mapping.length)invalidate();
  status.textContent=!story?'Complete valid comparison data first.':!assets.length?'No eligible images. Import permitted images into this project first.':!mapping.length?'Optional · no images selected.':review.checked?'Reviewed '+mapping.length+' image association(s).':'Review '+mapping.length+' selected image association(s) before generating.';
 }
 function render(){
  body.replaceChildren();
  if(!story)return;
  story.rows.forEach((row,index)=>{
   const card=el('div','','data-story-image-row'),label=el('label',row.label),select=el('select','','data-story-image-select'),thumb=el('img','','data-story-image-thumb'),detail=el('small');
   select.dataset.rowIndex=String(index);select.setAttribute('aria-label','Image for '+row.label);select.append(new Option('Native graphic (no image)',''));
   for(const a of assets)select.append(new Option(a.name+' — '+sourceLabel(a),a.id));
   select.value=mapping.find(m=>m.row_index===index)?.asset_id||'';
   thumb.hidden=true;thumb.alt='';thumb.width=112;thumb.height=76;thumb.onerror=()=>{thumb.hidden=true};
   label.append(select);card.append(label,thumb,detail);body.append(card);
   select.onchange=()=>{
    if(blocked)return;
    const next=mapping.filter(m=>m.row_index!==index);
    if(select.value)next.push({row_index:index,asset_id:select.value});
    try{mapping=validateDataStoryImages(story,next,context);invalidate();refresh();onChange();}
    catch(e){select.value=mapping.find(m=>m.row_index===index)?.asset_id||'';status.textContent=e.message;}
   };
  });
 }
 // Return whether any prior association or review became stale. The host
 // invalidates its exact data approval too; there is no silent substitution.
 function sync(nextStory,nextContext,isBlocked){
  story=nextStory;context=nextContext;blocked=!!isBlocked;assets=eligibleDataStoryImages(context?.assets);
  const nextScope=story?JSON.stringify([story,context.projectId,context.revision]):'',nextInventory=JSON.stringify(assets.map(a=>[a.id,a.name,a.url,a.source]));
  let stale=false;
  if(nextScope!==scope){stale=!!mapping.length||!!approval;scope=nextScope;mapping=[];invalidate();inventory='';}
  if(nextInventory!==inventory){stale=stale||!!mapping.length||!!approval;inventory=nextInventory;invalidate();mapping=mapping.filter(m=>assets.some(a=>a.id===m.asset_id));render();}
  else if(story&&body.children.length!==story.rows.length){render();}
  if(!story)body.replaceChildren();
  refresh();return stale;
 }
 review.onchange=()=>{
  try{approval=review.checked?approveDataStoryImages(story,mapping,context):null;}catch{invalidate();}
  refresh();onReview();
 };
 function payload(currentStory,currentContext){return reviewedDataStoryImagesPayload(currentStory,mapping,review.checked?approval:null,currentContext);}
 function ready(){try{if(!story)return false;payload(story,context);return true}catch{return false}}
 return Object.freeze({sync,reset,payload,ready});
}
