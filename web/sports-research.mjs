// Optional deterministic factual research for the existing Sports Dataset UI.
// No automatic Apply or Generate; a user must review the populated JSON.
export function installSportsResearch(api,toast){
 const dialog=document.getElementById('sportsDatasetDialog'),dataset=document.getElementById('sportsDatasetInput');
 if(!dialog||!dataset||document.getElementById('sportsResearchInput'))return;
 const row=document.createElement('section');row.className='sports-reference-research';
 const title=document.createElement('label');title.htmlFor='sportsResearchInput';title.textContent='Optional: research exact public EFHub cards';
 const input=document.createElement('textarea');input.id='sportsResearchInput';input.rows=2;input.maxLength=1400;
 input.placeholder='https://efhub.com/tier-list/community/… or exact player IDs / URLs, separated by commas';
 const button=document.createElement('button');button.id='sportsResearchFetch';button.type='button';button.textContent='Research public card facts';
 const browserBase=document.createElement('button');browserBase.type='button';browserBase.id='sportsResearchBrowserBase';browserBase.textContent='Research base facts with local browser';
 const browserSmart=document.createElement('button');browserSmart.type='button';browserSmart.id='sportsResearchBrowserSmart';browserSmart.textContent='Research Smart builds with local browser';
 const cancel=document.createElement('button');cancel.id='sportsResearchCancel';cancel.type='button';cancel.textContent='Cancel research';cancel.disabled=true;
 const status=document.createElement('p');status.id='sportsResearchStatus';status.setAttribute('role','status');status.className='muted';
 status.textContent='One exact community list or 1–7 exact cards. Reference-only reading, at least 5 seconds between requests; can take 40–125 seconds. No images, AI model or login.';
 row.append(title,input,button,browserBase,browserSmart,cancel,status);dataset.before(row);
 let busy=false,active=null,cancelled=false;
 async function stop(){
  if(!active)return;cancelled=true;cancel.disabled=true;status.textContent='Stopping the bounded public reference request…';
  try{await api('/api/sports-research/cancel',active)}catch(e){status.textContent=e.message}
 }
 cancel.onclick=()=>void stop();
 dialog.addEventListener('close',()=>{if(busy)void stop()});
 async function lookup(mode){
  if(busy)return;
  const query=input.value.trim();
  if(!query){status.textContent='Enter an exact public tier-list URL or 1–7 player IDs/URLs.';return}
  busy=true;cancelled=false;button.disabled=browserBase.disabled=browserSmart.disabled=true;input.disabled=true;status.textContent=mode==='native_base'?'Reading public reference pages with respectful delays. Please wait; no automatic generation.':'Using explicitly selected local browser, no image/media downloads or model input. Respectful delays; up to 7 minutes. No retry or automatic generation.';
  try{
   const s=await api('/api/state');
   const project_id=s.project_id,revision=s.project?.revision;
   if(!project_id||!Number.isInteger(revision))throw Error('Open a project and review again.');
   if(!dialog.open||cancelled)throw Error('Reference review closed.');
   active={request_id:crypto.randomUUID().replaceAll('-',''),project_id,revision};cancel.disabled=false;
   const r=await api('/api/sports-research/efhub',{...active,query,...(mode==='native_base'?{}:{mode})});
   const current=await api('/api/state');
   if(cancelled||!dialog.open||current.project_id!==project_id||current.project?.revision!==revision||r.project_id!==project_id||r.revision!==revision)throw Error('Project or dialog changed. Review again.');
   if(!Array.isArray(r.dataset?.cards)||!r.dataset.cards.length)throw Error('No validated exact cards returned.');
   dataset.value=JSON.stringify(r.dataset,null,2);dataset.dispatchEvent(new Event('input',{bubbles:true}));
   status.textContent=`Read ${r.dataset.cards.length} exact cards, checked ${r.dataset.checked_date}. Review all base facts and source URLs in the JSON${mode==='browser_smart'?' and actual Smart displayed builds (unknown controls remain unknown)':''}, then Apply dataset and Generate when ready.`;
   toast?.('EFHub factual reference snapshot ready for your review');
  }catch(e){status.textContent=`${e.message} You can still paste a manually verified Sports Dataset JSON below.`;}
  finally{busy=false;active=null;cancel.disabled=true;button.disabled=browserBase.disabled=browserSmart.disabled=false;input.disabled=false}
 }
 button.onclick=()=>void lookup('native_base');
 browserBase.onclick=()=>void lookup('browser_base');
 browserSmart.onclick=()=>void lookup('browser_smart');
}
