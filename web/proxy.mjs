// Optional low-resolution preview sources and deterministic media seeking.
// Strict frame capture always decodes the original source.
let api=null,notify=null,report=null,projectId='',assetKey='',videos=[],states=new Map(),busy=false,locked=false,pending=false,timer=null,requestEpoch=0,statusSeq=0,useProxy=true;
const failedProxy=new Set();
const failedOriginal=new Map();
const $=id=>document.getElementById(id);
export function proxyBusy(){return busy||pending||[...states.values()].some(x=>['encoding','cancelling'].includes(x.status))}
export function chooseSource(asset,strict,status,enabled=true,bad=false){
 const proxy=asset.kind==='video'&&!strict&&enabled&&!bad&&status?.status==='ready'&&typeof status.url==='string';
 return {url:proxy?status.url:asset.url,proxy:!!proxy};
}
function sourceFor(asset,strict){
 const status=states.get(asset.id);
 return chooseSource(asset,strict,status,useProxy,failedProxy.has(status?.url));
}
function controls(){
 if(!$('videoProxyPanel'))return;
 const select=$('proxyAsset'),selected=select.value,status=states.get(selected),current=videos.find(a=>a.id===selected);
 const active=videos.find(a=>['encoding','cancelling'].includes(states.get(a.id)?.status));
 $('videoProxyPanel').hidden=!videos.length;
 $('proxyMake').disabled=locked||proxyBusy()||!current||status?.status==='ready';
 $('proxyCancel').disabled=!active||status?.status==='cancelling'||pending;
 $('proxyCancel').hidden=!active;
 $('proxyUse').checked=useProxy;
 let label=status?.status==='ready'?`Preview proxy ready · ${(status.bytes/1048576).toFixed(1)} MiB`
  :status?.status==='encoding'?'Creating local proxy…'
  :status?.status==='cancelling'?'Cancelling proxy…'
  :status?.message||'Original preview · proxy optional';
 if(status?.status==='ready'&&failedProxy.has(status.url))label+=' · browser uses original';
 if(failedOriginal.has(selected)&&status?.status!=='ready')label+=' · original could not decode; try proxy';
 if(active&&active.id!==selected)label='Creating proxy for '+active.name;
 $('proxyStatus').textContent=label;
}
function schedule(){clearTimeout(timer);if(projectId&&videos.length&&proxyBusy())timer=setTimeout(refresh,600)}
async function refresh(){
 if(!api||!videos.length)return;
 const epoch=requestEpoch,id=projectId,serial=++statusSeq;
 try{
  const response=await api('/api/video/proxies');
  if(epoch!==requestEpoch||serial!==statusSeq||response.project_id!==id)return;
  const before=JSON.stringify([...states]),was=busy;
  for(const item of response.items)if(item.status==='ready'&&states.get(item.id)?.status!=='ready')failedProxy.delete(item.url);
  states=new Map(response.items.map(x=>[x.id,x]));busy=!!response.busy;
  controls();
  if(before!==JSON.stringify([...states])||was!==busy)notify?.();
 }catch(e){if(epoch===requestEpoch&&serial===statusSeq){$('proxyStatus').textContent='Proxy status unavailable';}}
 finally{if(epoch===requestEpoch&&serial===statusSeq)schedule()}
}
export function initProxyControls(callApi,onChange,onError){
 api=callApi;notify=onChange;report=onError;
 const panel=document.createElement('details');panel.id='videoProxyPanel';panel.hidden=true;
 const summary=document.createElement('summary');summary.textContent='Video preview proxies';panel.append(summary);
 const select=document.createElement('select');select.id='proxyAsset';select.setAttribute('aria-label','Video proxy source');select.onchange=controls;panel.append(select);
 const row=document.createElement('div');row.className='proxy-controls';
 const make=document.createElement('button');make.id='proxyMake';make.type='button';make.textContent='Create proxy';
 const cancel=document.createElement('button');cancel.id='proxyCancel';cancel.type='button';cancel.textContent='Cancel';cancel.hidden=true;
 const toggle=document.createElement('input');toggle.type='checkbox';toggle.id='proxyUse';toggle.checked=true;
 const label=document.createElement('label');label.append(toggle,document.createTextNode(' Use in preview'));
 row.append(make,cancel,label);panel.append(row);
 const status=document.createElement('small');status.id='proxyStatus';status.setAttribute('aria-live','polite');panel.append(status);
 const note=document.createElement('small');note.className='proxy-note';note.textContent='640-edge local cache; exports always use the original.';panel.append(note);
 $('assetGrid').before(panel);
 toggle.onchange=()=>{useProxy=toggle.checked;controls();notify?.()};
 async function action(cancelJob){
  if(pending)return;
  const active=videos.find(a=>['encoding','cancelling'].includes(states.get(a.id)?.status));
  const id=cancelJob?active?.id:select.value;
  if(!id)return;
  const epoch=requestEpoch;statusSeq++;clearTimeout(timer);pending=true;controls();notify?.();
  try{
   const result=await api('/api/video/'+encodeURIComponent(id)+'/proxy'+(cancelJob?'/cancel':''),{});
   if(epoch!==requestEpoch)return;
   states.set(id,result);busy=['encoding','cancelling'].includes(result.status);
  }catch(e){if(epoch===requestEpoch)report?.(e.message,true)}
  finally{if(epoch===requestEpoch){pending=false;controls();notify?.();void refresh()}}
 }
 make.onclick=()=>action(false);cancel.onclick=()=>action(true);
}
export function syncProxyControls(project,id,disabled){
 if(!$('videoProxyPanel'))return;
 locked=!!disabled;
 const next=(project?.assets||[]).filter(a=>a.kind==='video');
 const key=next.map(a=>a.id).join(',');
 if(id!==projectId||key!==assetKey){
  const switched=id!==projectId;
  requestEpoch++;statusSeq++;clearTimeout(timer);projectId=id;assetKey=key;videos=next;
  if(switched){states.clear();failedProxy.clear();failedOriginal.clear();busy=false;pending=false;}
  else for(const key of states.keys())if(!next.some(a=>a.id===key))states.delete(key);
  const select=$('proxyAsset'),previous=select.value;select.replaceChildren();
  for(const v of videos)select.add(new Option(v.name,v.id));
  if(videos.some(a=>a.id===previous))select.value=previous;
  controls();void refresh();
 }else{videos=next;controls()}
}
export function seekTarget(duration,t){
 if(!Number.isFinite(duration)||duration<=0||!Number.isFinite(t))throw Error('Video timing metadata unavailable');
 // Seek just inside the nominal frame boundary. WebM commonly quantizes
 // frame PTS to milliseconds (e.g. 20/30 becomes .667), so the exact
 // rational timestamp can otherwise select the previous frame.
 return Math.max(0,Math.min(t<0?0:t+.001,Math.max(0,duration-Math.min(.001,duration/2))));
}
function dispose(element){if(element?.tagName==='VIDEO'){element.pause();element.removeAttribute('src');element.load()}}
async function loadVideo(url,name){
 const element=document.createElement('video');element.muted=true;element.playsInline=true;element.preload='auto';
 try{
  await new Promise((resolve,reject)=>{
   const cleanup=()=>{clearTimeout(timer);element.removeEventListener('loadeddata',ready);element.removeEventListener('error',bad)};
   const ready=()=>{cleanup();resolve()};
   const bad=()=>{cleanup();reject(Error('Unsupported video codec: '+name))};
   const timer=setTimeout(()=>{cleanup();reject(Error('Video load timeout: '+name))},8000);
   // Register listeners before setting src, including when data is cached.
   element.addEventListener('loadeddata',ready,{once:true});element.addEventListener('error',bad,{once:true});
   element.src=url;if(element.readyState>=2)ready();
  });
  return element;
 }catch(e){dispose(element);throw e}
}
export async function loadVisualAsset(asset,strict,cache){
 let choice=sourceFor(asset,strict);
 for(let attempt=0;attempt<2;attempt++){
  const key=asset.id+':'+choice.url;
  if(cache.has(key)){const hit=cache.get(key);cache.delete(key);cache.set(key,hit);return hit}
  let element=null;
  try{
   if(asset.kind==='image'){element=new Image();element.src=choice.url;await element.decode()}
   else if(asset.kind==='video')element=await loadVideo(choice.url,asset.name);
   else return null;
  }catch(e){
   if(choice.proxy){failedProxy.add(choice.url);controls();choice={url:asset.url,proxy:false};continue}
   if(asset.kind==='video'){failedOriginal.set(asset.id,e.message);controls();throw Error((strict?'Original video cannot decode for export: ':'Original video cannot decode: ')+asset.name+'. Proxy is preview-only; use a browser-compatible full-resolution source.')}
   throw e;
  }
  cache.set(key,element);
  while(cache.size>6){const oldest=cache.keys().next().value;dispose(cache.get(oldest));cache.delete(oldest)}
  return element;
 }
 return null;
}
// HTMLMediaElement seeked means the decoder has settled, not that the new
// video frame has reached the compositor. In Chromium an immediate drawImage
// can still read the previous frame, despite currentTime already being correct.
// Observe presentation before drawing. The rAF fallback covers seeks inside
// the same VFR/source-frame interval (which may emit no new-frame callback).
const presentedPts=new WeakMap();
export async function seekVideo(video,t){
 const target=seekTarget(video.duration,t);
 if(Math.abs(video.currentTime-target)<.0001&&!video.seeking&&video.readyState>=2)return;
 await new Promise((resolve,reject)=>{
  let frameHandle=null,raf=null,settled=false,presented=false,turns=0;
  const previous=presentedPts.get(video);
  const cleanup=()=>{clearTimeout(timer);if(raf!==null)cancelAnimationFrame(raf);if(frameHandle!==null)video.cancelVideoFrameCallback?.(frameHandle);for(const name of ['seeked','loadeddata','canplay'])video.removeEventListener(name,ready);for(const name of ['error','abort','emptied'])video.removeEventListener(name,bad)};
  const precise=()=>!video.seeking&&video.readyState>=2&&Math.abs(video.currentTime-target)<.002;
  const done=()=>{if(!precise())return;cleanup();resolve()};
  const barrier=()=>{raf=null;if(!settled||!precise())return;if(presented||++turns>=2){done();return}raf=requestAnimationFrame(barrier)};
  const ready=()=>{if(!precise()||settled)return;settled=true;if(presented){done();return}raf=requestAnimationFrame(barrier)};
  const onFrame=(_now,metadata)=>{frameHandle=null;presentedPts.set(video,metadata.mediaTime);if(previous===undefined||metadata.mediaTime!==previous){presented=true;if(settled&&precise()){done();return}}
   if(frameHandle===null&&typeof video.requestVideoFrameCallback==='function')frameHandle=video.requestVideoFrameCallback(onFrame);
  };
  const bad=()=>{cleanup();reject(Error('Video seek failed'))};
  const timer=setTimeout(()=>{cleanup();reject(Error('Video seek/presentation exceeded 8 seconds'))},8000);
  for(const name of ['seeked','loadeddata','canplay'])video.addEventListener(name,ready);
  for(const name of ['error','abort','emptied'])video.addEventListener(name,bad);
  try{if(typeof video.requestVideoFrameCallback==='function')frameHandle=video.requestVideoFrameCallback(onFrame);video.currentTime=target;queueMicrotask(ready)}catch(e){cleanup();reject(e)}
 });
}
