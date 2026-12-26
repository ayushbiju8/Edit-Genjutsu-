// Approved YouTube Data API small-use attribution artwork, unchanged bytes:
// https://developers.google.com/youtube/terms/branding-guidelines
const ICON='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAB0AAAAVCAYAAAC6wOViAAAACXBIWXMAAAsSAAALEgHS3X78AAABWklEQVRIib2WvUvDQBiHnxxOfqVCsYtgQHASDBhwbPEfUPAPqEtHwUFwLnSogoPg4lYXQXCoo4ume9SKm1NchEKRBL9dzuGa1g+QJKX3wA057s1zB8f9XkNKSRfDKQAZwO5N/vn+jwBo/ppzAR/p+V2NlBIMxwbqwHTMn6ehAawgvUBgOFZnN4MUAuRRB0MAa4A5YGFPbDiWAAqahBG2QF0U7dL52MsvDtpU18N+rSLR6qnJF7aKJo/nIatLrymdVjJpxMS4ycnOMLfHLexZTdKIuZkc10dQ322RGYtd1p80Yjmf42z/WZ/04/OdUuWNxeJo3JKhvoTbhyHVmknwlKgsnfTmrs3KZhb/Ic1L5ieTNq5GKFXAvcymkHWlhmTBRT3GuigLVAbqxBWoWNNJUwA14F6TcE+FuPQCVLydDlAWAmWktwFRu/Id1bpEcWd1RlKa9O7Kj/4I4AvzBFzWdJbbwQAAAABJRU5ErkJggg==';
const $=id=>document.getElementById(id);
let refs=null,ctx=null,pending=false,epoch=0,contextKey='';
const node=(tag,text='',className='')=>{const el=document.createElement(tag);el.textContent=text;if(className)el.className=className;return el};
function external(text,href){const a=node('a',text);a.href=href;a.target='_blank';a.rel='noopener noreferrer';a.referrerPolicy='no-referrer';return a}
export function referenceLink(topic){const u=new URL('https://www.youtube.com/results');u.searchParams.set('search_query',topic);return u.href}
export function safeReference(c){
 if(typeof c?.video_id!=='string'||!/^[-_A-Za-z0-9]{11}$/.test(c.video_id)||typeof c.title!=='string'||typeof c.channel!=='string'||!c.title.trim()||!c.channel.trim())return null;
 const url='https://www.youtube.com/watch?v='+c.video_id;
 if(c.url!==url)return null;
 return {url,title:c.title.slice(0,200),channel:c.channel.slice(0,100)};
}
function clear(){epoch++;refs.results.replaceChildren();refs.status.textContent='';refs.status.classList.remove('source-error')}
function status(text,error=false){refs.status.textContent=text;refs.status.classList.toggle('source-error',error)}
function fallback(topic){const row=node('li','','source-links');row.append(external('Open this topic on YouTube ↗',referenceLink(topic)));refs.results.append(row)}
async function search(){
 const topic=refs.query.value.trim(),state=ctx.getContext();
 if(!topic||[...topic].length>160){status('Enter an explicit public topic (1–160 characters).',true);return}
 if(pending||state.blocked||!state.project)return;
 clear();const requestEpoch=epoch;pending=true;syncYoutubeReference();status('Searching YouTube reference titles…');
 try{
  const response=await ctx.api('/api/sources/youtube',{query:topic,project_id:state.projectId,revision:state.project.revision});
  if(epoch!==requestEpoch||!refs.dialog.open)return;
  const current=ctx.getContext();if(current.projectId!==state.projectId||current.project?.revision!==state.project.revision)return;
  if(!response.configured){status('Optional YouTube API key is not configured. Use the search link below; no API request was sent.');fallback(topic);return}
  const matches=(Array.isArray(response.results)?response.results:[]).slice(0,5).map(safeReference).filter(Boolean);
  for(const match of matches){const row=node('li','','youtube-reference-result');row.append(external(match.title,match.url),node('span',match.channel));refs.results.append(row)}
  status(matches.length?matches.length+' YouTube references · metadata only, not importable.':'No matching video references found.');
  fallback(topic);
 }catch(e){if(epoch===requestEpoch&&refs.dialog.open){status(e.message,true);fallback(topic)}}
 finally{pending=false;syncYoutubeReference()}
}
export function initYoutubeReference(options){
 ctx=options;const dialog=$('webSourceDialog'),query=$('sourceTopic');if(!dialog||!query)return;
 const panel=node('section','','youtube-reference'),heading=node('h3');
 const brand=external('','https://www.youtube.com/');const icon=document.createElement('img');icon.src=ICON;icon.alt='YouTube';icon.width=29;icon.height=21;brand.append(icon);heading.append(brand,node('span','YouTube references'));
 const description=node('p','Optional: this action sends only the public topic above to YouTube via your locally configured API key. Titles and links are shown temporarily; no media is downloaded or imported.','muted');
 const button=node('button','Find YouTube references');button.id='youtubeReferenceSearch';button.type='button';
 const info=node('div','','source-links');info.append(external('YouTube Terms','https://www.youtube.com/t/terms'),external('Google privacy policy','https://policies.google.com/privacy'));
 const statusNode=node('div');statusNode.id='youtubeReferenceStatus';statusNode.role='status';
 const results=node('ul','','youtube-reference-results');results.id='youtubeReferenceResults';
 panel.append(heading,description,button,info,statusNode,results);
 $('sourceReferences').after(panel);refs={dialog,query,button,status:statusNode,results};
 button.onclick=()=>void search();query.addEventListener('input',()=>{clear();syncYoutubeReference()});
 dialog.addEventListener('close',()=>{clear();syncYoutubeReference()});
 syncYoutubeReference();
}
export function syncYoutubeReference(){
 if(!refs)return;const state=ctx.getContext(),key=state.projectId+':'+state.project?.revision;
 if(contextKey!==key){contextKey=key;clear()}
 refs.button.disabled=pending||state.blocked||!state.project;
}
