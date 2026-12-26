// Audio role selection and decoded waveform visualization. Keep this module
// independent of the editor's rendering loop and timeline drag implementation.
const roles = [['narration','Narration · Voice'],['music','Music bed'],['sfx','Sound effect'],['ignore','Do not use automatically']];
const trackMap = {narration:'Voice',music:'Music',sfx:'SFX'};
const audioTracks = new Set(['Voice','Music','SFX']);
const selectedRoles = new Map();
const waves = new Map();
const SVG_NS = 'http://www.w3.org/2000/svg';

function defaultRole(project, asset) {
  const clip = project.clips.find(c => c.asset_id === asset.id && audioTracks.has(c.track));
  if (clip) return {Voice:'narration',Music:'music',SFX:'sfx'}[clip.track];
  // Legacy default, visible and changeable: first audio file is narration.
  return !project.clips.some(c=>audioTracks.has(c.track))
    && project.assets.find(a=>a.kind==='audio')?.id === asset.id ? 'narration' : 'ignore';
}
export function roleForAsset(project, asset) {
  return selectedRoles.get(asset.id) ?? defaultRole(project,asset);
}
export function trackForAsset(project, asset) {
  return trackMap[roleForAsset(project,asset)] || 'Voice';
}
export function audioRoles(project) {
  return Object.fromEntries(project.assets.filter(a=>a.kind==='audio').map(a=>[a.id,roleForAsset(project,a)]));
}
let button, dialog, list, getProject;
export function initAudioControls(projectGetter) {
  if (button) return;
  getProject = projectGetter;
  const panelHead=document.querySelector('.assets .panelhead');
  if (!panelHead) return;
  button=document.createElement('button');
  button.id='audioRolesButton';button.type='button';button.className='small-btn';button.textContent='♪ Audio roles';button.hidden=true;
  panelHead.append(button);
  dialog=document.createElement('dialog');dialog.id='audioRolesDialog';
  const title=document.createElement('h3');title.textContent='Imported audio roles';
  const explain=document.createElement('p');explain.textContent='Choose the narration, optional music bed and effects for Generate edit. Only Narration is sent to your locally configured speech recognizer.';
  list=document.createElement('div');list.className='audio-role-list';
  const done=document.createElement('button');done.type='button';done.className='primary';done.textContent='Done';done.onclick=()=>dialog.close();
  dialog.append(title,explain,list,done);document.body.append(dialog);
  button.onclick=()=>{renderRoleRows();dialog.showModal()};
  const style=document.createElement('style');
  style.textContent=`
#audioRolesButton{font-size:10px;white-space:nowrap;padding:3px 7px}
#audioRolesDialog{background:#22163f;color:#f2eafb;border:1px solid #77539d;border-radius:10px;width:min(460px,92vw);padding:20px;box-shadow:0 18px 80px #0008}
#audioRolesDialog::backdrop{background:#0e0a19b8}
#audioRolesDialog h3{font-size:16px;margin:0 0 8px}
#audioRolesDialog p{font-size:12px;color:#c6b6de;line-height:1.5}
.audio-role-list{max-height:42vh;overflow:auto;margin:14px 0}
.audio-role-row{display:grid;grid-template-columns:minmax(0,1fr) minmax(130px,1fr);gap:12px;align-items:center;padding:8px 0;border-top:1px solid #483263}
.audio-role-row span{white-space:nowrap;text-overflow:ellipsis;overflow:hidden}
.audio-role-row select{min-width:0}
.clip .audio-wave{position:absolute;left:3px;right:3px;bottom:0;top:auto;width:calc(100% - 6px);height:48%;pointer-events:none;border-radius:0;opacity:.72;color:#291c3c}
.clip.has-waveform .clip-label{position:relative;align-self:flex-start;line-height:13px;z-index:1;max-width:100%}
`;
  document.head.append(style);
}
function renderRoleRows() {
  const p=getProject?.();if(!p||!list)return;
  list.replaceChildren();
  for(const a of p.assets.filter(a=>a.kind==='audio')){
    const row=document.createElement('label');row.className='audio-role-row';
    const name=document.createElement('span');name.textContent=a.name;name.title=a.name;
    const select=document.createElement('select');select.dataset.assetId=a.id;
    select.setAttribute('aria-label','Role for '+a.name);
    for(const [value,label] of roles){const opt=document.createElement('option');opt.value=value;opt.textContent=label;select.append(opt)}
    select.value=roleForAsset(p,a);
    select.onchange=()=>{
      // Enforce one narrator and music bed in the UI, while the server validates.
      if(select.value==='narration' || select.value==='music'){
        for (const other of p.assets.filter(a=>a.kind==='audio'&&a.id!==select.dataset.assetId)){
          if(roleForAsset(p,other)===select.value)selectedRoles.set(other.id,'ignore');
        }
      }
      selectedRoles.set(a.id,select.value);renderRoleRows();
    };
    row.append(name,select);list.append(row);
  }
}
export function refreshAudioControls(project,busy=false) {
  if(!button)return;
  const assets=project.assets.filter(a=>a.kind==='audio');
  button.hidden=!assets.length;button.disabled=busy;
  button.textContent='♪ Audio roles ('+assets.length+')';
  if(dialog.open)renderRoleRows();
}
export function waveformPath(peaks) {
  if(!Array.isArray(peaks)||!peaks.length)return '';
  const n=peaks.length;let d='';
  for(let i=0;i<n;i++){
    let p=Math.min(1,Math.max(0,Number(peaks[i])||0));
    // Slight dynamic expansion makes quiet but real sound visible; no fake data.
    let h=p===0?0.2:Math.max(.9,Math.sqrt(p)*9);
    d+='M'+(i+.5).toFixed(1)+','+(10-h).toFixed(2)+'V'+(10+h).toFixed(2);
  }
  return d;
}
export function attachWaveform(container, clip, api) {
  if (!audioTracks.has(clip.track)||!clip.asset_id||clip.duration<=0) return;
  const svg=document.createElementNS(SVG_NS,'svg');svg.classList.add('audio-wave');
  svg.setAttribute('preserveAspectRatio','none');svg.setAttribute('aria-hidden','true');
  container.append(svg);
  const key=[clip.asset_id,clip.source_in.toFixed(4),clip.duration.toFixed(4)].join(':');
  let promise=waves.get(key);
  if(!promise){
    const params=new URLSearchParams({start:clip.source_in,duration:clip.duration});
    promise=api('/api/audio/'+encodeURIComponent(clip.asset_id)+'/waveform?'+params)
      .then(r=>{if(!Array.isArray(r.peaks))throw Error('No waveform samples');return r.peaks;})
      .catch(()=>{waves.delete(key);return null;});
    waves.set(key,promise);
    while(waves.size>60)waves.delete(waves.keys().next().value);
  }
  promise.then(peaks=>{
    if(!peaks?.length||!container.isConnected)return;
    svg.setAttribute('viewBox','0 0 '+peaks.length+' 20');
    const path=document.createElementNS(SVG_NS,'path');
    path.setAttribute('d',waveformPath(peaks));path.setAttribute('stroke','currentColor');
    path.setAttribute('stroke-width','.85');path.setAttribute('stroke-linecap','round');
    svg.replaceChildren(path);container.classList.add('has-waveform');
  });
}
