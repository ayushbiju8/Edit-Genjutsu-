// Local workspace library. Imported instructions are untrusted text; never
// rendered as HTML, executed, fetched remotely, or sent without run consent.
const MAX_SELECTED=2, MAX_FILES=40, MAX_MARKDOWN=65536, MAX_REFERENCE=49152, MAX_TEXT=196608;
const $=id=>document.getElementById(id);
const node=(tag,text='',cls='')=>{const el=document.createElement(tag);el.textContent=text;if(cls)el.className=cls;return el};
const refs=/^references\/.+\.(?:md|txt|json|yaml|yml|csv|tsv)$/i;
let ctx,ui,items=[],selected=new Map(),pending=false,projectKey='',inputFiles=[];
const signature=s=>({id:s.id,revision:s.revision,hash:s.hash});
const same=(a,b)=>a&&b&&a.id===b.id&&a.revision===b.revision&&a.hash===b.hash;
const providerName=p=>({freellm:'FreeLLMAPI',antigravity:'Antigravity CLI',local:'Local planner'}[p]||'selected provider');
export function validateSkillSelection(selection,provider,consent){
 if(!selection.length)return {};
 if(provider!=='freellm')throw Error('Imported skills require the configured FreeLLMAPI tool-free planner. Deselect skills for local or Antigravity planning.');
 if(selection.length>MAX_SELECTED||new Set(selection.map(s=>s.id)).size!==selection.length)throw Error('Select at most two distinct skills.');
 if(!consent)throw Error('Approve sharing the selected skill text with '+providerName(provider)+' for this run, or deselect the skills.');
 return {skill_selections:selection.map(signature),share_skills:true};
}
function relative(file,folder){
 if(!folder)return file.name;
 const parts=String(file.webkitRelativePath||'').split('/');
 if(parts.length<2||!parts[0])throw Error('Choose a single local folder containing SKILL.md.');
 return parts.slice(1).join('/');
}
export async function buildSkillImport(files,folder=false){
 if(!files.length||files.length>MAX_FILES+1)throw Error('Select SKILL.md or a folder with at most 40 other files.');
 if(!folder&&(files.length!==1||files[0].name!=='SKILL.md'))throw Error('Choose the file named SKILL.md.');
 if(folder&&new Set(files.map(f=>String(f.webkitRelativePath||'').split('/')[0])).size!==1)throw Error('Select one skill folder.');
 const seen=new Set(),parsed=files.map(f=>{
  const path=relative(f,folder);
  if(!path||new TextEncoder().encode(path).length>240||path.split('/').some(p=>!p||p.startsWith('.')||p.endsWith(' ')||/[\\:\x00-\x1f]/.test(p))||seen.has(path.toLowerCase()))throw Error('Invalid or duplicate skill file path.');
  seen.add(path.toLowerCase());return {path,f};
 });
 const md=parsed.find(x=>x.path==='SKILL.md');
 if(!md||parsed.filter(x=>x.path.split('/').at(-1)==='SKILL.md').length!==1)throw Error('The folder must contain exactly one root SKILL.md.');
 if(md.f.size<1||md.f.size>MAX_MARKDOWN)throw Error('SKILL.md must be 1–64 KiB.');
 const markdown=await md.f.text(),inventory=[];let total=md.f.size;
 for(const {path,f} of parsed){
  if(path==='SKILL.md')continue;
  if(refs.test(path)){
   if(f.size>MAX_REFERENCE)throw Error('Text reference exceeds 48 KiB: '+path);
   total+=f.size;if(total>MAX_TEXT)throw Error('Imported text exceeds 192 KiB.');
   inventory.push({path,text:await f.text()});
  }else inventory.push({path,bytes:f.size});
 }
 return {markdown,files:inventory,authorized:true};
}
function resetConsent(){if(ui){ui.share.checked=false;ui.revisionShare.checked=false}}
function status(message,error=false){ui.status.textContent=message;ui.status.classList.toggle('skills-error',error)}
function contextMatches(key){return ctx.getContext().projectId===key}
function setBusy(value){pending=value;renderList();ctx.changed();syncSkills()}
function replaceList(result){
 const next=Array.isArray(result.skills)?result.skills:[];
 let stale=false;
 for(const [id,s] of selected)if(!same(s,next.find(x=>x.id===id))){selected.delete(id);stale=true}
 items=next;
 const replacement=ui.replace.value;ui.replace.replaceChildren(new Option('Add as new skill',''));
 for(const skill of items)ui.replace.append(new Option('Replace '+skill.name+' · r'+skill.revision,skill.id));
 if(items.some(x=>x.id===replacement))ui.replace.value=replacement;
 if(stale){resetConsent();status('One selected skill changed or was removed. Review and select it again.',true)}
 renderList();syncSkills();
}
const glue=new Set(['the','and','for','with','from','make','this','that','video','edit','editing','skill','skills','use','your','create','into','about','have','you','can']);
function tokens(text){return new Set((String(text||'').toLocaleLowerCase().match(/[\p{L}\p{N}]+/gu)||[]).filter(t=>t.length>2&&!glue.has(t)))}
export function rankSkills(items,brief){
 const query=tokens(brief);
 return items.map((skill,index)=>({skill,index,matches:[...tokens(skill.name+' '+skill.description)].filter(x=>query.has(x)).length}))
  .sort((a,b)=>b.matches-a.matches||a.index-b.index);
}
function renderList(){
 if(!ui)return;
 const query=ui.search.value.toLocaleLowerCase().trim(),visible=rankSkills(items.filter(s=>String(s.name+' '+s.description).toLocaleLowerCase().includes(query)),$('brief')?.value);
 ui.list.replaceChildren();
 if(!visible.length)ui.list.append(node('p',query?'No matching skills.':'No imported skills. Choose a local SKILL.md to start.','muted'));
 for(const {skill:s,matches} of visible){
  const row=node('div','','skill-row'),label=node('label','','skill-label'),check=node('input');check.type='checkbox';check.dataset.skillId=s.id;check.checked=selected.has(s.id);
  check.setAttribute('aria-label','Use skill '+s.name);
  check.disabled=pending||(!check.checked&&selected.size>=MAX_SELECTED);
  check.onchange=()=>{if(check.checked&&selected.size<MAX_SELECTED)selected.set(s.id,signature(s));else selected.delete(s.id);resetConsent();renderList();syncSkills()};
  const copy=node('div');copy.append(node('strong',s.name),node('small',s.description));if(matches)copy.append(node('small','Matches '+matches+' brief term'+(matches===1?'':'s'),'skill-match'));label.append(check,copy);
  const review=node('button','Review','small-btn');review.type='button';review.disabled=pending;review.dataset.reviewSkill=s.id;review.onclick=()=>void preview(s);
  const del=node('button','Delete','small-btn');del.type='button';del.disabled=pending;del.dataset.deleteSkill=s.id;del.onclick=()=>void remove(s);
  row.append(label,review,del);ui.list.append(row);
 }
}
async function reload(){
 const key=ctx.getContext().projectId;
 setBusy(true);status('Loading local skill metadata…');
 try{const result=await ctx.api('/api/skills');if(!contextMatches(key))return;status('Choose up to two skills. Name/description matches to your brief are shown first; review the text before using them.');replaceList(result)}
 catch(e){if(contextMatches(key))status(e.message,true)}
 finally{setBusy(false)}
}
async function preview(s){
 if(pending)return;const key=ctx.getContext().projectId;
 setBusy(true);ui.preview.replaceChildren(node('p','Reading local text…'));
 try{
  const result=await ctx.api('/api/skills/detail',{id:s.id});
  if(!contextMatches(key))return;
  const skill=result.skill;if(!same(s,skill))throw Error('Skill changed. Reopen the library to review the new revision.');
  ui.preview.replaceChildren(node('h3',skill.name),node('p','Revision '+skill.revision+' · '+(skill.license||'License not declared'),'muted'),
   node('h4','SKILL.md'),node('pre',skill.markdown||''));
  if(skill.compatibility)ui.preview.append(node('p','Compatibility: '+skill.compatibility,'muted'));
  if(skill.allowed_tools)ui.preview.append(node('p','Declared tools are informational; not granted automatically.','muted'));
  ui.preview.append(node('h4','Local resource inventory'));
  for(const f of skill.files||[])ui.preview.append(node('p',f.path+' · '+f.bytes+' bytes · '+(f.supported?'Readable text reference':'Inventory only · not executed or sent'),'muted'));
  for(const ref of skill.resources||[]){ui.preview.append(node('h4',ref.path),node('pre',ref.text))}
 }catch(e){if(contextMatches(key))ui.preview.replaceChildren(node('p',e.message,'skills-error'))}
 finally{setBusy(false)}
}
async function remove(s){
 if(pending||!window.confirm('Delete local skill “'+s.name+'”? This does not delete your original file.'))return;
 const key=ctx.getContext().projectId;setBusy(true);
 try{
  const result=await ctx.api('/api/skills/delete',signature(s));if(!contextMatches(key))return;
  selected.delete(s.id);resetConsent();ui.preview.replaceChildren();status('Skill removed from the workspace library.');replaceList(result);
 }catch(e){if(contextMatches(key))status(e.message,true)}finally{setBusy(false)}
}
async function importSelected(){
 if(pending||!ui.rights.checked||!inputFiles.length)return;
 const key=ctx.getContext().projectId;setBusy(true);status('Checking selected local files…');
 try{
  const existing=items.find(s=>s.id===ui.replace.value);
  if(existing&&!window.confirm('Replace local skill “'+existing.name+'” revision '+existing.revision+' with these files?'))return;
  const replace=existing?signature(existing):null;
  let result;
  if(ui.zip.files.length){
   const file=inputFiles[0];
   if(inputFiles.length!==1||file.size<1||file.size>10*1024*1024||!/\.zip$/i.test(file.name))throw Error('Choose one ZIP file up to 10 MiB.');
   const body=new FormData();body.append('file',file);body.append('authorized','true');if(replace)body.append('replace',JSON.stringify(replace));
   result=await ctx.api('/api/skills/import-zip',body,'POST',null);
  }else{
   const payload=await buildSkillImport(inputFiles,ui.folder.files.length>0);
   if(!contextMatches(key))return;
   if(replace)payload.replace=replace;
   result=await ctx.api('/api/skills/import',payload);
  }
  if(!contextMatches(key))return;
  ui.file.value='';ui.folder.value='';ui.zip.value='';ui.replace.value='';inputFiles=[];ui.rights.checked=false;ui.fileInfo.textContent='No files chosen.';
  status('Imported local skill. Review it before selection/use.');replaceList(result);
 }catch(e){if(contextMatches(key))status(e.message,true)}finally{setBusy(false)}
}
function consentLabel(mode){
 const provider=mode==='revision'?$('revisionProvider').value:$('provider').value;
 const box=mode==='revision'?ui.revisionShare:ui.share;
 const text=mode==='revision'?ui.revisionText:ui.shareText;
 box.disabled=pending||!selected.size||provider!=='freellm'||ctx.getContext().blocked;
 box.parentElement.hidden=!selected.size;
 text.textContent=provider==='freellm'?
   'Send '+selected.size+' selected skill(s) and supported text references to '+providerName(provider)+' for this run only.':
   'Imported skills require FreeLLMAPI. Choose it, or deselect skills.';
}
export function syncSkills(){
 if(!ui)return;
 const c=ctx.getContext();
 if(projectKey!==c.projectId){projectKey=c.projectId;selected.clear();resetConsent();ui.preview.replaceChildren();renderList()}
 ui.button.textContent='Skills'+(selected.size?' · '+selected.size:'');ui.button.disabled=!c.projectId||c.blocked||pending;
 ui.file.disabled=ui.folder.disabled=ui.zip.disabled=ui.replace.disabled=ui.rights.disabled=pending;ui.close.disabled=pending;
 ui.importButton.disabled=pending||!ui.rights.checked||!inputFiles.length;
 consentLabel('generate');consentLabel('revision');
}
export function skillsPayload(provider,mode='generate'){
 if(!ui)return {};
 const box=mode==='revision'?ui.revisionShare:ui.share;
 const result=validateSkillSelection([...selected.values()],provider,box.checked);
 resetConsent();return result;
}
export function resetRevisionSkillsConsent(){if(ui){ui.revisionShare.checked=false;syncSkills()}}
export function skillsBusy(){return pending}
export function initSkills(options){
 ctx=options;
 const button=node('button','Skills','small-btn');button.id='skillsButton';button.type='button';button.title='Manage and select local editing skills';
 document.querySelector('.brief .panelhead').append(button);
 const dialog=document.createElement('dialog');dialog.id='skillsDialog';
 dialog.innerHTML='<h2>Skills library</h2><p class="muted">Add local Agent Skills-style instructions to guide the FreeLLMAPI tool-free planner. Review before use. Scripts, assets and remote tools are not executed or fetched; only supported text can be shared. Local and Antigravity planning cannot use imported guidance here. Marketplace-only skills (such as Agensi) must be used through their own authorized agent connection.</p><section class="skills-import"><h3>Import local skill</h3><div class="skills-file-row"><label class="small-btn">SKILL.md<input id="skillsFile" type="file" accept=".md,text/markdown,text/plain" hidden></label><label class="small-btn">Skill folder<input id="skillsFolder" type="file" webkitdirectory multiple hidden></label><label class="small-btn">ZIP archive<input id="skillsZip" type="file" accept=".zip,application/zip" hidden></label><span id="skillsFileInfo">No files chosen.</span></div><label class="skills-check"><input id="skillsImportConsent" type="checkbox"> I have permission to copy this skill and selected text references into my local library.</label><label>Import mode <select id="skillsReplace"><option value="">Add as new skill</option></select></label><button type="button" id="skillsImport" class="primary" disabled>Import</button></section><input id="skillsSearch" type="search" placeholder="Search name or description" aria-label="Search local skills"><div id="skillsStatus" role="status"></div><div id="skillsSelection"></div><section id="skillsPreview" aria-label="Skill instructions and resources"></section><div class="dialog-actions"><button id="skillsClose" type="button">Done</button></div>';
 document.body.append(dialog);
 function checkbox(id,anchor){
  const label=node('label','','skills-consent checkline');label.hidden=true;
  const input=node('input');input.type='checkbox';input.id=id;
  const span=node('span');label.append(input,span);anchor.before(label);return {input,span};
 }
 const share=checkbox('skillsShare',document.querySelector('.brief .run-controls')),revision=checkbox('revisionSkillsShare',$('revisionForm').querySelector('.dialog-actions'));
 ui={button,dialog,file:$('skillsFile'),folder:$('skillsFolder'),zip:$('skillsZip'),replace:$('skillsReplace'),fileInfo:$('skillsFileInfo'),rights:$('skillsImportConsent'),importButton:$('skillsImport'),search:$('skillsSearch'),list:$('skillsSelection'),preview:$('skillsPreview'),status:$('skillsStatus'),close:$('skillsClose'),share:share.input,shareText:share.span,revisionShare:revision.input,revisionText:revision.span};
 button.onclick=()=>{if(!ctx.getContext().blocked&&!pending){ui.preview.replaceChildren();dialog.showModal();void reload()}};
 ui.close.onclick=()=>{if(!pending)dialog.close()};dialog.addEventListener('cancel',e=>{if(pending)e.preventDefault()});
 ui.search.oninput=renderList;ui.rights.onchange=syncSkills;ui.importButton.onclick=()=>void importSelected();
 function picked(input){for(const other of [ui.file,ui.folder,ui.zip])if(other!==input)other.value='';inputFiles=Array.from(input.files||[]);ui.rights.checked=false;ui.fileInfo.textContent=inputFiles.length?inputFiles.length+' local file(s) selected':'No files chosen.';syncSkills()}
 ui.file.onchange=()=>picked(ui.file);ui.folder.onchange=()=>picked(ui.folder);ui.zip.onchange=()=>picked(ui.zip);
 $('provider').addEventListener('change',()=>{resetConsent();syncSkills()});$('revisionProvider').addEventListener('change',()=>{ui.revisionShare.checked=false;syncSkills()});
 syncSkills();
}
