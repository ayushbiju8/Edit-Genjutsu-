// Local-only dataset form. Native Rust validates the exact schema before the
// Director may reset the timeline; nothing from this form reaches a model.
const $=id=>document.getElementById(id);
let activeProject=null,dataset=null,persisted='',refs=null,activeAssets=[],mapping={},mapDraft={},mode='base';
function el(tag,id,text=''){const e=document.createElement(tag);if(id)e.id=id;e.textContent=text;return e}
function status(message,error=false){refs.status.textContent=message;refs.status.classList.toggle('sports-error',error)}
function active(){return $('provider').value==='local'&&$('localDesign').value==='sports'}
function syncButton(){
 if(!refs)return;
 refs.button.hidden=!active();
 refs.button.textContent=dataset?('Player data · '+dataset.cards.length+' '+mode+' cards ✓'):'＋ Sports player dataset';
}
function renderMapping(d){
 if(!refs)return;
 refs.mediaMap.replaceChildren();
 if(!d?.cards?.length){refs.mediaMap.hidden=true;refs.confirmRow.hidden=true;return}
 refs.mediaMap.hidden=false;
 const note=el('p','','Optional: use + Import in the editor first, then map your own full in-game card screenshots/videos to exact player IDs. The complete source is shown inside an inset, with no crop, visual alteration or isolated artwork. Otherwise original neutral role badges are used.');refs.mediaMap.append(note);
 const local=activeAssets.filter(a=>['image','video'].includes(a.kind)&&!a.source&&!a.voiceover);
 const ids=new Set(d.cards.map(c=>String(c.efhub_id)));
 for(const id of Object.keys(mapDraft))if(!ids.has(id)||!local.some(a=>a.id===mapDraft[id]))delete mapDraft[id];
 for(const card of d.cards){
  const id=String(card.efhub_id),row=el('label','',''+String(card.name??'Player')+' · '+id+' ');
  const picker=el('select','');picker.dataset.sportsPlayer=id;picker.add(new Option('Original role badge (no capture)',''));
  for(const a of local){if(a.efhub_capture&&(a.efhub_capture.player_id!==id||(refs.mode.value==='smart')!==!!a.efhub_capture.trained))continue;const label=a.efhub_capture?' · '+a.efhub_capture.display_condition.replaceAll('_',' ')+' · display '+a.efhub_capture.display_ovr:(a.kind==='video'?' · '+a.duration.toFixed(1)+'s':'');picker.add(new Option(a.name+label,a.id))}
  picker.value=mapDraft[id]||'';if(!picker.value)delete mapDraft[id];
  picker.onchange=()=>{if(picker.value)mapDraft[id]=picker.value;else delete mapDraft[id];refs.confirm.checked=false;refs.confirmRow.hidden=!Object.keys(mapDraft).length};
  row.append(picker);refs.mediaMap.append(row);
 }
 refs.confirmRow.hidden=!Object.keys(mapDraft).length;
}
function parse(text){
 if(text.length>65536||new TextEncoder().encode(text).length>65536)throw Error('Dataset JSON must be at most 64 KiB');
 const data=JSON.parse(text);
 if(!data||typeof data!=='object'||Array.isArray(data)||!Array.isArray(data.cards)||data.cards.length<1||data.cards.length>10)throw Error('Expected a SportsDataset JSON object with 1–10 cards');
 if(data.cards.some(c=>!c||typeof c!=='object'||typeof c.name!=='string'||typeof c.efhub_id!=='string'||!/^\d{1,20}$/.test(c.efhub_id)))throw Error('Each card needs a player name and numeric eFHUB ID string before mapping.');
 return data;
}
export function sportsDatasetForGeneration(){
 if(!active())return undefined;
 if(!dataset){refs.dialog.showModal();refs.input.focus();throw Error('Import and apply a Sports dataset first')}
 return structuredClone(dataset);
}
// Captures remain proposals until user checks full-context rights/mapping
// confirmation and explicitly applies the dataset. No auto Generate.
export function proposeSportsCaptures(proposed,trained){
 if(!refs||!refs.dialog.open)return false;
 const d=parse(refs.input.value);if(Object.keys(trained||{}).length){d.trained_builds={...(d.trained_builds||{}),...trained};refs.input.value=JSON.stringify(d,null,2);refs.mode.value='smart'}const ids=new Set(d.cards.map(c=>c.efhub_id));
 for(const [id,assetId]of Object.entries(proposed||{})){
  if(!ids.has(id)||!activeAssets.some(a=>a.id===assetId&&a.efhub_capture?.player_id===id))return false;
 }
 Object.assign(mapDraft,proposed);refs.confirm.checked=false;renderMapping(d);
 status('Contextual screenshots proposed. Review each displayed condition, confirm the mapping and Apply dataset.');
 return true;
}
export function sportsBuildModeForGeneration(){return active()?mode:'base'}
function completeSmart(d){return d?.cards?.length>0&&d.cards.every(c=>d.trained_builds?.[c.efhub_id]?.build_mode==='smart')}
export function sportsMediaForGeneration(){
 return active()?structuredClone(mapping):{};
}
export function syncSportsProject(project,projectId){
 if(!refs||!project)return;
 activeAssets=project.assets||[];
 const serialized=JSON.stringify([project.sports_dataset||null,project.sports_media||{},project.sports_build_mode||'base']);
 if(projectId!==activeProject){
  activeProject=projectId;persisted=serialized;dataset=project.sports_dataset?structuredClone(project.sports_dataset):null;
  mode=project.sports_build_mode||'base';refs.mode.value=mode;mapping=structuredClone(project.sports_media||{});mapDraft=structuredClone(mapping);refs.confirm.checked=!!Object.keys(mapping).length;
  refs.input.value=dataset?JSON.stringify(dataset,null,2):'';
  if(dataset){$('provider').value='local';$('localDesign').disabled=false;$('localDesign').value='sports'}
  else if($('localDesign').value==='sports')$('localDesign').value='classic';
  renderMapping(dataset);
  status(dataset?'Saved supplied snapshot. Review or replace it.':'Paste or import exact source JSON.');
 }else if(serialized!==persisted){
  persisted=serialized;
  if(project.sports_dataset){dataset=structuredClone(project.sports_dataset);mode=project.sports_build_mode||'base';refs.mode.value=mode;mapping=structuredClone(project.sports_media||{});mapDraft=structuredClone(mapping);refs.confirm.checked=!!Object.keys(mapping).length;refs.input.value=JSON.stringify(dataset,null,2);renderMapping(dataset);status('Snapshot saved in this project. Source credits export with the video.')}
 }
 const scripts=(project.clips||[]).filter(c=>c.track==='Scenes'&&c.narration).sort((a,b)=>a.start-b.start);
 refs.scripts.hidden=!scripts.length;refs.scriptText.textContent=scripts.map(c=>`${c.start.toFixed(2)}s · ${c.text}\n${c.narration}`).join('\n\n');
 syncButton();
}
export function installSports(){
 const design=$('localDesign');
 design.add(new Option('Sports / Player Card Analysis','sports'));
 if(!Array.from($('duration').options).some(o=>o.value==='60'))$('duration').add(new Option('60 sec','60'));
 const button=el('button','sportsDatasetButton','＋ Sports player dataset');button.type='button';button.className='small-btn';button.hidden=true;
 design.parentElement.after(button);
 const dialog=el('dialog','sportsDatasetDialog');
 const title=el('h2','', 'Sports / Player Card Analysis');dialog.append(title);
 dialog.append(el('p','','Paste or import an exact eFHUB base-card snapshot (1–10 cards). The native editor checks schema, source ID/URL and numeric bounds before generating; supplied facts are not independently confirmed by import. No external model or game artwork download. Example format: dated condition note, optional community pack/count, cards with exact player ID, role, base OVR, stats, skills and source URL.'));
 const modeLabel=el('label','','Build mode '),modePicker=el('select','sportsBuildMode');modePicker.add(new Option('Base / zero progression','base'));modePicker.add(new Option('Smart / observed full allocation','smart'));modePicker.value='base';modeLabel.append(modePicker);dialog.append(modeLabel,el('p','','Smart needs an actual observed full-point build for every exact card. Manager/boosters may vary; Max OVR is a different mode and not supported yet. Base remains separate.'));
 const input=el('textarea','sportsDatasetInput');input.rows=11;input.placeholder='Paste supplied SportsDataset JSON…';input.setAttribute('aria-label','Sports dataset JSON');dialog.append(input);
 const fileLabel=el('label','','Import JSON file '),file=el('input','sportsDatasetFile');file.type='file';file.accept='.json,application/json';fileLabel.append(file);dialog.append(fileLabel);
 const st=el('p','sportsDatasetStatus','Paste or import exact source JSON.');st.setAttribute('role','status');dialog.append(st);
 const mediaMap=el('div','sportsMediaMap');mediaMap.hidden=true;dialog.append(mediaMap);
 const confirmRow=el('label','sportsConfirmRow',''),confirm=el('input','sportsMediaConfirm');confirm.type='checkbox';confirmRow.append(confirm,document.createTextNode(' I confirm I am authorized to use the mapped full card screens/context captures, their player IDs match, and I reviewed any boosted or uncertain displayed condition.'));confirmRow.hidden=true;dialog.append(confirmRow);
 const scripts=el('details','sportsScript');scripts.hidden=true;scripts.append(el('summary','','Generated scene narration (saved)'),el('pre','sportsScriptText'));dialog.append(scripts);
 const actions=el('div','sportsDatasetActions'),close=el('button','sportsDatasetClose','Close'),apply=el('button','sportsApplyDataset','Apply dataset');close.type=apply.type='button';apply.className='primary';actions.append(close,apply);dialog.append(actions);document.body.append(dialog);
 refs={dialog,button,input,file,mode:modePicker,status:st,scripts,scriptText:$('sportsScriptText'),mediaMap,confirm,confirmRow};
 button.onclick=()=>{try{renderMapping(parse(input.value))}catch{renderMapping(null)}dialog.showModal();input.focus()};
 modePicker.onchange=()=>{refs.confirm.checked=false;try{renderMapping(parse(input.value));status(modePicker.value==='smart'?'Review complete observed Smart builds before Apply. Only matching Smart captures are valid for Smart.':'Base overlay selected.')}catch{}};
 close.onclick=()=>dialog.close();
 input.addEventListener('input',()=>{try{const d=parse(input.value);if(completeSmart(d))modePicker.value='smart';renderMapping(d);status(`${d.cards.length} cards queued for native validation. Apply dataset to use it.`)}catch(e){renderMapping(null);status(input.value.trim()?String(e.message):'Paste or import exact source JSON.',!!input.value.trim())}});
 file.onchange=async()=>{try{const f=file.files?.[0];if(!f)return;if(f.size>65536)throw Error('Dataset file must be at most 64 KiB');input.value=await f.text();input.dispatchEvent(new Event('input'));}catch(e){status(e.message,true)}finally{file.value=''}};
 apply.onclick=()=>{try{const next=parse(input.value);if(modePicker.value==='smart'&&!completeSmart(next))throw Error('Observe and review a Smart build for every card first. No base substitution.');renderMapping(next);if(Object.keys(mapDraft).length&&!confirm.checked)throw Error('Confirm your mapped full card-screen captures before applying');if(new Set(Object.values(mapDraft)).size!==Object.keys(mapDraft).length)throw Error('Each player needs a distinct mapped capture');dataset=next;mode=modePicker.value;mapping=structuredClone(mapDraft);if(dataset.cards.length>=9&&Number($('duration').value)<60)$('duration').value='60';status('Dataset selected. Native validation occurs before the timeline is changed.');syncButton();dialog.close()}catch(e){status(e.message,true)}};
 design.addEventListener('change',()=>{
   syncButton();if(active()){
    // A card-by-card edit needs reading time. Select a useful default; the
    // user can still choose another duration, subject to native bounds.
    if(Number($('duration').value)<45)$('duration').value='45';
    if(!dataset){renderMapping(null);dialog.showModal();input.focus()}
   }
 });
 $('provider').addEventListener('change',syncButton);
}
