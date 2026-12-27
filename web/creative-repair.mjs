// Explicit one-change repair from measured scheduled source reuse. The chosen
// asset is already in this project. No model, fetch, similarity or relevance claim.
let ctx,ui,review=null,pending=false,choice=null;
const $=id=>document.getElementById(id);
const node=(tag,text='',cls='')=>{const el=document.createElement(tag);el.textContent=text;if(cls)el.className=cls;return el};
function keyMatches(){const c=ctx.getContext();return !!review&&c.projectId===review.project_id&&c.project?.revision===review.revision}
function pct(n){return Number.isFinite(n)?n.toFixed(1)+'%':'—'}
function seconds(n){return Number.isFinite(n)?n.toFixed(1)+'s':'—'}
function safeThumbnail(asset){
 if(typeof asset.url==='string'&&/^\/media\/[a-f0-9]{32}\.(?:png|jpg|jpeg|webp|gif|bmp|avif)$/i.test(asset.url)){
  const img=document.createElement('img');img.alt='';img.src=asset.url;return img
 }
 return null
}
function setBusy(v){pending=v;ctx.changed();syncCreativeRepair()}
function status(message,error=false){ui.status.textContent=message;ui.status.classList.toggle('source-error',error)}
function renderMotion(){
 ui.motionContent.replaceChildren();ui.motionConsent.checked=false;
 const result=review?.motion_review;
 ui.motionSection.hidden=result?.status!=='available';
 if(ui.motionSection.hidden)return false;
 const plan=result.plan;
 const compare=node('div','','repair-comparison'),row=node('div');
 row.append(node('span','Longest scheduled unanimated still'),node('strong',seconds(plan.before_longest_static_seconds)+' → '+seconds(plan.after_longest_static_seconds)));compare.append(row);
 ui.motionContent.append(compare,node('p',plan.targets.length+' eligible full-bleed cinema photo(s) · '+plan.scheduled_motion_frames+' additional scheduled motion frames. Existing sources, text, transitions, timing and audio stay unchanged.','muted'));
 const list=node('ul','','repair-motion-targets'),fps=ctx.getContext().project.fps;
 for(const t of plan.targets){
  const a=ctx.getContext().project.assets.find(a=>a.id===t.asset_id);
  list.append(node('li',(a?.name||'Imported still')+' · '+seconds(t.start_frame/fps)+'–'+seconds((t.start_frame+t.frames)/fps)+' · scale 100% → 106%'));
 }
 ui.motionContent.append(list);return true;
}
function render(){
 ui.content.replaceChildren();choice=null;const hasMotion=renderMotion();
 if(!review)return;
 const plan=review.review;
 if(plan?.status!=='available'){status(hasMotion?'No eligible source replacement. Review the optional motion polish below.':(plan?.reason||'No eligible fix found.'));return}
 const s=plan.suggestion;
 const old=node('div','','repair-current');const photo=safeThumbnail(s.current_asset);if(photo)old.append(photo);
 const label=node('div','');label.append(node('strong',s.current_asset.name),node('span',`Target shot: ${seconds(s.clip_start_seconds)}–${seconds(s.clip_start_seconds+s.clip_duration_seconds)} · ${s.fit} fit stays unchanged`));old.append(label);ui.content.append(old)
 const compare=node('div','','repair-comparison');
 const describe=(title,before,after)=>{const row=node('div','');row.append(node('span',title),node('strong',`${before} → ${after}`));compare.append(row)}
 describe('Dominant scheduled still share',pct(s.before.dominant_still_pct),pct(s.after.dominant_still_pct));
 describe('Longest scheduled still hold',seconds(s.before.longest_base_still_hold_seconds),seconds(s.after.longest_base_still_hold_seconds));
 describe('Longest unanimated base still hold',seconds(s.before.longest_unanimated_base_still_hold_seconds),seconds(s.after.longest_unanimated_base_still_hold_seconds));
 ui.content.append(compare,node('p','Choose one unused imported image that actually belongs in this story. The editor does not check its meaning or framing. Only that shot’s source changes; audio, text, timing, existing crop/fit, edits and source credits remain intact.','muted'));
 const pick=node('div','','repair-choices');
 for(const asset of s.choices){
  const row=node('label','','repair-choice'),input=document.createElement('input');input.type='radio';input.name='creative-repair-choice';input.value=asset.asset_id;
  input.onchange=()=>{choice=input.value;syncCreativeRepair()};
  const img=safeThumbnail(asset);row.append(input);if(img)row.append(img);row.append(node('span',asset.name));pick.append(row);
 }
 ui.content.append(pick);status(hasMotion?'Choose a source replacement or review the separate photo motion proposal.':'Review the proposed change, choose a replacement and press Apply.');
}
async function open(){
 const c=ctx.getContext();if(pending||c.blocked||!c.project)return;
 review=null;choice=null;ui.content.replaceChildren();ui.motionSection.hidden=true;ui.motionConsent.checked=false;status('Checking scheduled source reuse and unanimated stills…');ui.dialog.showModal();setBusy(true);
 try{
  review=await ctx.api('/api/creative-repair/preview',{project_id:c.projectId,revision:c.project.revision});
  if(!keyMatches())throw Error('Project changed. Close and review again.');
  render();
 }catch(e){review=null;status(e.message,true)}finally{setBusy(false)}
}
async function apply(){
 if(pending||!choice||!keyMatches()||review.review.status!=='available')return;
 const target=review.review.suggestion;const req={project_id:review.project_id,revision:review.revision,clip_id:target.clip_id,asset_id:choice};
 setBusy(true);status('Applying your selected source…');
 try{
  const result=await ctx.api('/api/creative-repair/apply',req);
  await ctx.refresh(result);
  ui.dialog.close();ctx.notice('Selected still replaced. Preview the shot; one Undo restores the previous source.')
 }catch(e){review=null;choice=null;ui.content.replaceChildren();status(e.message,true)}finally{setBusy(false)}
}
async function applyMotion(){
 if(pending||!ui.motionConsent.checked||!keyMatches()||review?.motion_review?.status!=='available')return;
 const req={project_id:review.project_id,revision:review.revision,authorized:true,plan:review.motion_review.plan};
 setBusy(true);status('Applying approved native photo motion…');
 try{
  const result=await ctx.api('/api/creative-repair/apply-motion',req);
  await ctx.refresh(result);
  ui.dialog.close();ctx.notice('Photo motion added. Preview the crop; one Undo restores the original stills.');
 }catch(e){review=null;choice=null;ui.content.replaceChildren();ui.motionSection.hidden=true;status(e.message,true)}
 finally{setBusy(false)}
}
export function initCreativeRepair(options){
 ctx=options;
 const button=node('button','Improve edit','small-btn');button.type='button';button.id='improveEdit';button.title='Review measured source repetition or static photo motion';
 document.querySelector('.brief .panelhead').append(button);
 const dialog=document.createElement('dialog');dialog.id='creativeRepairDialog';
 dialog.innerHTML='<h2>Improve edit · measured fixes</h2><p class="muted">Optional source replacement or subtle native photo motion. No AI call, download or automatic substitution.</p><div id="repairStatus" role="status"></div><div id="repairContent"></div><section id="repairMotionSection" hidden><h3>Photo motion polish</h3><div id="repairMotionContent"></div><label class="repair-motion-consent"><input id="repairMotionConsent" type="checkbox"> Add a 100–106% center push to these stills (up to 6% extra crop). I want motion instead of an intentional static hold.</label><button type="button" id="repairMotionApply" class="primary" disabled>Apply motion polish</button></section><div class="source-actions"><button type="button" id="repairClose">Close</button><button type="button" id="repairApply" class="primary" disabled>Apply selected replacement</button></div>';
 document.body.append(dialog);
 ui={button,dialog,status:$('repairStatus'),content:$('repairContent'),close:$('repairClose'),apply:$('repairApply'),motionSection:$('repairMotionSection'),motionContent:$('repairMotionContent'),motionConsent:$('repairMotionConsent'),motionApply:$('repairMotionApply')};
 button.onclick=()=>void open();ui.apply.onclick=()=>void apply();ui.motionApply.onclick=()=>void applyMotion();ui.motionConsent.onchange=syncCreativeRepair;ui.close.onclick=()=>dialog.close();dialog.addEventListener('cancel',e=>{if(pending)e.preventDefault()});
 dialog.addEventListener('close',()=>{review=null;choice=null;syncCreativeRepair()});syncCreativeRepair();
}
export function creativeRepairBusy(){return pending}
export function syncCreativeRepair(){
 if(!ui)return;const c=ctx.getContext();
 ui.button.disabled=pending||c.blocked||!c.project?.clips?.length;ui.close.disabled=pending;
 ui.apply.disabled=pending||c.blocked||!choice||!keyMatches()||review?.review?.status!=='available';
 ui.motionConsent.disabled=pending||c.blocked||!keyMatches();ui.motionApply.disabled=pending||c.blocked||!ui.motionConsent.checked||!keyMatches()||review?.motion_review?.status!=='available';
 if(ui.dialog.open&&review&&!keyMatches()&&!pending){status('Project changed. Close and review again.',true)}
}
