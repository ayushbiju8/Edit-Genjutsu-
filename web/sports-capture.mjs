// Explicit optional contextual capture. Native service only accepts exact
// public IDs, reviewed data, and rights opt-in; no automatic Generate.
import {proposeSportsCaptures} from './sports.mjs';
let available=false,busy=false,refs=null;
const $=id=>document.getElementById(id);
export function efhubCaptureBusy(){return busy}
export function setEfhubCaptureAvailable(value){available=!!value;syncButton()}
function syncButton(){
 if(!refs)return;
 refs.button.disabled=!available||busy||!refs.valid;
 refs.cancel.disabled=!busy||!refs.active;
 if(!available)refs.status.textContent='Optional capture is disabled. See local Python + Playwright / Chromium setup in EFHUB_CAPTURE.md. Manual local full-screen mapping remains available.';
}
export function installSportsCapture({api,toast,refresh,changed}){
 const dialog=$('sportsDatasetDialog'),input=$('sportsDatasetInput');if(!dialog||!input)return;
 const section=document.createElement('section');section.className='sports-reference-capture';
 const title=document.createElement('h3');title.textContent='Optional: capture intact public EFHub pages';
 const note=document.createElement('p');note.textContent='Ordinary full 1440×1080 page screenshots only. No artwork extraction, model input, login or bypass. Capture is reference context, not a reuse license. Verify rights before publishing. Choose Base or Smart above. Smart captures the actual full-point Smart build and its data in the same page visit. Choose 1–7 exact reviewed cards; can take several minutes with public-page delays.';
 const choices=document.createElement('div');choices.id='sportsCaptureChoices';
 const rights=document.createElement('input');rights.type='checkbox';rights.id='sportsCaptureRights';
 const rl=document.createElement('label');rl.append(rights,document.createTextNode(' I explicitly request these intact public reference pages and have permission for my intended use.'));
 const observed=document.createElement('input');observed.type='checkbox';observed.id='sportsCaptureObserved';
 const ol=document.createElement('label');ol.append(observed,document.createTextNode(' Permit separately labelled boosted / uncertain displayed conditions if the base page cannot be verified. Review before mapping.'));
 const button=document.createElement('button');button.type='button';button.id='sportsCaptureFetch';button.textContent='Capture selected full pages / chosen build';
 const cancel=document.createElement('button');cancel.type='button';cancel.id='sportsCaptureCancel';cancel.textContent='Cancel after current page';
 const status=document.createElement('p');status.id='sportsCaptureStatus';status.setAttribute('role','status');
 section.append(title,note,choices,rl,ol,button,cancel,status);input.after(section);
 refs={button,cancel,status,valid:false,active:null};let selected=new Set(),currentIds='';
 function dataset(){
  const d=JSON.parse(input.value);
  if(!Array.isArray(d.cards)||d.cards.length<1||d.cards.length>10||d.cards.some(c=>!c||typeof c.efhub_id!=='string'||!/^\d{1,20}$/.test(c.efhub_id)||c.url!=='https://efhub.com/players/'+c.efhub_id))throw Error('Review exact EFHub card JSON first.');
  return d;
 }
 function rebuild(){
  choices.replaceChildren();
  try{
   const d=dataset(),ids=d.cards.map(c=>c.efhub_id).join(',');
   if(ids!==currentIds){selected=new Set(d.cards.slice(0,7).map(c=>c.efhub_id));currentIds=ids;rights.checked=false}
   for(const card of d.cards){
    const label=document.createElement('label'),check=document.createElement('input');check.type='checkbox';check.checked=selected.has(card.efhub_id);
    check.onchange=()=>{if(check.checked)selected.add(card.efhub_id);else selected.delete(card.efhub_id);rights.checked=false;refs.valid=selected.size>=1&&selected.size<=7;syncButton()};
    label.append(check,document.createTextNode(' '+card.name+' · '+card.efhub_id));choices.append(label);
   }
   refs.valid=selected.size>=1&&selected.size<=7;
  }catch{refs.valid=false;currentIds='';selected.clear()}
  syncButton();
 }
 input.addEventListener('input',rebuild);
 // Directly opening a saved projected dataset does not dispatch input.
 $('sportsDatasetButton')?.addEventListener('click',rebuild);
 $('localDesign')?.addEventListener('change',rebuild);
 async function stop(){
  if(!refs.active)return;cancel.disabled=true;status.textContent='Stopping after the current bounded public page; no partial import…';
  try{await api('/api/sports-capture/cancel',refs.active)}catch(e){status.textContent=e.message}
 }
 cancel.onclick=()=>void stop();dialog.addEventListener('close',()=>{if(busy)void stop()});
 button.onclick=async()=>{
  if(busy||!available)return;
  if(!rights.checked){status.textContent='Confirm intended contextual capture rights first.';return}
  let d;try{d=dataset()}catch(e){status.textContent=e.message;return}
  if(selected.size<1||selected.size>7){status.textContent='Select one to seven exact cards.';return}
  const text=input.value,ids=[...selected],allowObserved=observed.checked,buildMode=$('sportsBuildMode').value;busy=true;changed?.();syncButton();rights.disabled=observed.disabled=true;
  status.textContent='Capturing ordinary public viewport pages at paced intervals. No timeline replacement; assets validate as an atomic batch.';
  try{
   const s=await api('/api/state');
   if(!dialog.open||text!==input.value||buildMode!==$('sportsBuildMode').value||ids.join(',')!==[...selected].join(','))throw Error('Capture review changed before the request; review again.');
   refs.active={request_id:crypto.randomUUID().replaceAll('-',''),project_id:s.project_id,revision:s.project.revision};
   syncButton();
   const r=await api('/api/sports-capture/efhub',{...refs.active,dataset:d,card_ids:ids,rights_confirmed:true,allow_observed_display:allowObserved,build_mode:buildMode});
   await refresh();
   if(!dialog.open||text!==input.value||buildMode!==$('sportsBuildMode').value||r.project_id!==refs.active.project_id||!proposeSportsCaptures(r.mapping,r.trained_builds)){
    status.textContent='Validated captures were imported. Dataset/dialog changed; review and map manually. No generation occurred.';return;
   }
   const conditions=r.assets.map(a=>a.efhub_capture?.display_condition);
   const observedCount=conditions.filter(c=>!['base_verified','smart_verified'].includes(c)).length;
   status.textContent='Imported '+r.assets.length+' intact '+buildMode+' full pages atomically; '+observedCount+' observed boosted/uncertain. Review mapping/conditions, confirm and Apply dataset before Generate.';
   toast?.('EFHub contextual captures ready for review');
  }catch(e){status.textContent=e.message+' No automatic retry or bypass.'}
  finally{busy=false;refs.active=null;rights.disabled=observed.disabled=false;changed?.();syncButton()}
 };
 rebuild();
}
