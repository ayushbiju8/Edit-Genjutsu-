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
// Strict original export uses a separate video cache and independently
// confirmed presentation timestamp. A preview seek can never reuse it.
const strictInitial=new WeakMap(),strictConfirmed=new WeakMap(),initialHandles=new WeakMap();
function clearInitial(video){const h=initialHandles.get(video);if(h!==undefined)video.cancelVideoFrameCallback?.(h);initialHandles.delete(video);strictInitial.delete(video)}
function dispose(element){if(element?.tagName==='VIDEO'){clearInitial(element);strictConfirmed.delete(element);element.pause();element.removeAttribute('src');element.load()}}
export function releaseVisualCache(cache){if(!cache)return;for(const element of cache.values())dispose(element);cache.clear()}
async function loadVideo(url,name,strict=false){
 const element=document.createElement('video');element.muted=true;element.playsInline=true;element.preload='auto';
 if(strict&&typeof element.requestVideoFrameCallback!=='function')throw Error('Strict video export requires browser frame-presentation callbacks');
 try{
  await new Promise((resolve,reject)=>{
   const cleanup=()=>{clearTimeout(timer);element.removeEventListener('loadeddata',ready);element.removeEventListener('error',bad)};
   const ready=()=>{cleanup();resolve()};
   const bad=()=>{cleanup();reject(Error('Unsupported video codec: '+name))};
   const timer=setTimeout(()=>{cleanup();reject(Error('Video load timeout: '+name))},8000);
   // Register listeners before setting src, including when data is cached.
   element.addEventListener('loadeddata',ready,{once:true});element.addEventListener('error',bad,{once:true});
   if(strict){
    const h=element.requestVideoFrameCallback((_now,m)=>{initialHandles.delete(element);if(Number.isFinite(m.mediaTime)&&Number.isFinite(m.presentationTime))strictInitial.set(element,m.mediaTime)});
    initialHandles.set(element,h);
   }
   element.src=url;if(element.readyState>=2)ready();
  });
  return element;
 }catch(e){dispose(element);throw e}
}
export async function loadVisualAsset(asset,strict,cache){
 if(strict&&asset.kind==='video'&&(typeof HTMLVideoElement.prototype.requestVideoFrameCallback!=='function'||typeof HTMLVideoElement.prototype.cancelVideoFrameCallback!=='function'))
  throw Error('Strict video export requires browser frame-presentation callbacks; use a supported browser');
 let choice=sourceFor(asset,strict);
 for(let attempt=0;attempt<2;attempt++){
  const key=asset.id+':'+choice.url;
  if(cache.has(key)){const hit=cache.get(key);cache.delete(key);cache.set(key,hit);return hit}
  let element=null;
  try{
   if(asset.kind==='image'){element=new Image();element.src=choice.url;await element.decode()}
   else if(asset.kind==='video')element=await loadVideo(choice.url,asset.name,strict);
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
// FFprobe's sorted local original packet presentation index lets strict
// export distinguish an intentional same source frame (VFR/low FPS) from
// a stale previous texture. Never infer this from the output frame rate.
const validatedTimings=new WeakSet();
export function expectedVideoFrame(timing,target){
 const pts=timing?.pts;
 if(!timing||typeof timing!=='object'||!Number.isFinite(target))throw Error('Original video presentation timing is unavailable; export again');
 if(!validatedTimings.has(timing)){
  if(!Number.isFinite(timing.origin)||!Array.isArray(pts)||!pts.length||pts.length>120000||pts.some((v,k)=>!Number.isFinite(v)||v<0||(k>0&&v-pts[k-1]<.0005)))
   throw Error('Original video presentation timing is malformed; start a new export');
  // The response is immutable for this export job. Check once, not at
  // every seek; the native index already enforces the same bounds.
  Object.freeze(pts);Object.freeze(timing);validatedTimings.add(timing);
 }
 let lo=0,hi=pts.length;
 while(lo<hi){const mid=(lo+hi)>>1;if(pts[mid]<=target+.00025)lo=mid+1;else hi=mid}
 const index=lo-1;
 if(index<0)throw Error('Requested source interval precedes the first confirmed video presentation');
 const p=pts[index],left=index>0?p-pts[index-1]:Infinity,right=index+1<pts.length?pts[index+1]-p:Infinity;
 if(!Number.isFinite(p)||left<=0||right<=0)throw Error('Original video presentation timing is ambiguous');
 return {index,pts:p,tolerance:Math.min(.0015,left/3,right/3)};
}
const ptsMatches=(a,b)=>Number.isFinite(a)&&Math.abs(a-b.pts)<=b.tolerance;
const STRICT_SEEK_INITIAL_MS=4000,STRICT_SEEK_ACTIVE_MAX_MS=12000;
// A slow original VP8/long-GOP decode can still be actively seeking at
// the first deadline. Extend only that in-progress seek, never evidence
// acceptance, and retain a hard bound even if it never settles.
export function strictSeekWaitRemaining(elapsed,seeking,readyState){
 if(!Number.isFinite(elapsed)||elapsed<0)return 0;
 const limit=seeking||readyState<2?STRICT_SEEK_ACTIVE_MAX_MS:STRICT_SEEK_INITIAL_MS;
 return Math.max(0,limit-elapsed);
}
// Select a known distinct original presentation interval for the bounded
// recovery. Do not re-seek a frame that may already be displayed, since
// paused same-interval seeks may emit no fresh rVFC.
export function strictSeekRecoveryTarget(timing,duration,expected,currentIndex,observedPts,confirmedPts){
 const indexFor=(pts)=>{
  if(!Number.isFinite(pts))return -1;
  let floor=-1;try{floor=expectedVideoFrame(timing,pts).index}catch{}
  // A presentation callback can report a known PTS a fraction of a
  // millisecond early. Classify its nearest *matching* interval before
  // falling back to the containing index; never reuse it for confirmation.
  for(const i of [floor,floor+1])if(i>=0&&i<timing.pts.length){
   const candidate=expectedVideoFrame(timing,timing.pts[i]);
   if(ptsMatches(pts,candidate))return i;
  }
  return floor;
 };
 const observedIndex=indexFor(observedPts),confirmedIndex=indexFor(confirmedPts);
 const excluded=new Set([expected.index,currentIndex,observedIndex,confirmedIndex]);
 for(const delta of [1,-1,2,-2]){
  const i=expected.index+delta;if(i<0||i>=timing.pts.length||excluded.has(i))continue;
  const target=seekTarget(duration,timing.pts[i]),e=expectedVideoFrame(timing,target);
  if(e.index===i)return {target,expected:e};
 }
 return null;
}
function compositorTurns(){
 return new Promise((resolve,reject)=>{
  let raf=null,n=0;const timer=setTimeout(()=>{if(raf!==null)cancelAnimationFrame(raf);reject(Error('Video presentation barrier exceeded 2 seconds'))},2000);
  const tick=()=>{if(++n>=2){clearTimeout(timer);resolve()}else raf=requestAnimationFrame(tick)};
  raf=requestAnimationFrame(tick);
 });
}
function strictPresentationError(message,stalled=false,observedPts=null){
 const error=Error(message);
 error.strictPresentationFailure=true;error.stalledDecoder=stalled;error.observedPts=observedPts;
 return error;
}
// This wrapper never accepts a presentation on its own. A second decoder
// must pass the same strict seek as the first. Only a presentation failure
// (not invalid timing, unsupported sources or other errors) permits one
// new original decoder for this frame; cancellation forbids recovery.
export async function strictFrameWithFreshDecoder({load,seek,discard,isCancelled=()=>false}){
 const check=()=>{if(isCancelled())throw Error('Export cancelled')};
 check();let element=await load();check();
 try{await seek(element);check();return element}
 catch(error){
  check();if(!error?.strictPresentationFailure)throw error;
  discard(element);check();
  element=await load();check();
  try{await seek(element);check();return element}
  catch(recovery){check();throw Error('Fresh original decoder could not confirm the requested frame: '+recovery.message)}
 }
}
export async function loadStrictVideoFrame(asset,t,timing,cache,isCancelled){
 if(!timing)throw Error('Original video presentation index missing; start a new export');
 if(!cache||asset.kind!=='video')throw Error('Strict original video export cache is unavailable');
 return strictFrameWithFreshDecoder({
  load:()=>loadVisualAsset(asset,true,cache),
  seek:video=>strictSeekVideo(video,t,timing,isCancelled),
  discard:video=>{for(const [key,current] of cache)if(current===video){cache.delete(key);dispose(video);break}},
  isCancelled
 });
}
async function strictSeekOnce(video,target,expected,isCancelled=()=>false){
 if(isCancelled())throw Error("Export cancelled");
 strictConfirmed.delete(video);
 await new Promise((resolve,reject)=>{
  let handle=null,raf=null,settled=false,matched=false,turns=0,finished=false,timer=null,cancelTimer=null,lastObserved=null,matchedAt=null;
  const issued=performance.now();
  const cleanup=()=>{if(finished)return;finished=true;clearTimeout(timer);clearInterval(cancelTimer);if(raf!==null)cancelAnimationFrame(raf);if(handle!==null)video.cancelVideoFrameCallback(handle);for(const n of ['seeked','loadeddata','canplay'])video.removeEventListener(n,ready);for(const n of ['error','abort','emptied'])video.removeEventListener(n,bad)};
  const precise=()=>!video.seeking&&video.readyState>=2&&Math.abs(video.currentTime-target)<.002;
  const barrier=()=>{
   raf=null;if(finished||!settled||!matched||!precise())return;
   // rVFC proves the expected original PTS was submitted. Wait for the
   // compositor to publish it before drawImage; never use a timer alone.
   if(++turns<2){raf=requestAnimationFrame(barrier);return}
   cleanup();strictConfirmed.set(video,expected.pts);resolve();
  };
  const schedule=()=>{if(!finished&&settled&&matched&&precise()&&raf===null)raf=requestAnimationFrame(barrier)};
  const ready=()=>{if(precise()){settled=true;schedule()}};
  const next=()=>{handle=video.requestVideoFrameCallback(onFrame)};
  const onFrame=(_now,m)=>{
   handle=null;if(finished)return;
   // Ignore pre-seek callbacks and different source PTS even when
   // currentTime already claims the requested target.
   if(Number.isFinite(m.presentationTime)&&m.presentationTime>=issued-.5&&Number.isFinite(m.mediaTime)){
    lastObserved=m.mediaTime;
    if(ptsMatches(m.mediaTime,expected)){matched=true;matchedAt=performance.now();schedule();return}
   }
   next();
  };
  const bad=()=>{const error=video.error?.code===4?Error('Original video codec unsupported for strict export'):strictPresentationError('Original video seek failed during strict export',video.seeking||video.readyState<2);cleanup();reject(error)};
  cancelTimer=setInterval(()=>{if(isCancelled()){cleanup();reject(Error('Export cancelled'))}},100);
  const deadline=()=>{
   if(finished)return;
   const now=performance.now(),elapsed=now-issued;
   // A seek may settle just as its seeked/rVFC delivery is queued. Likewise
   // exact presentation near the deadline still needs both compositor turns.
   // Observe actual state but never synthesize a presentation callback.
   const pendingEvents=!settled&&precise();
   if(pendingEvents)ready();
   let left=strictSeekWaitRemaining(elapsed,video.seeking||pendingEvents,video.readyState);
   if(matched&&settled&&precise()&&matchedAt!==null)
    left=Math.max(left,Math.max(0,Math.min(STRICT_SEEK_ACTIVE_MAX_MS-elapsed,2000-(now-matchedAt))));
   // Browser timers may fire a tiny amount early. A bounded continuation
   // allows a real pending decode to finish; only rVFC plus the existing
   // precise readiness and compositor barriers can actually confirm it.
   if(left>0){timer=setTimeout(deadline,Math.max(1,left));return}
   const error=strictPresentationError('Could not confirm original video presentation at '+expected.pts.toFixed(6)+' seconds (seeking '+video.seeking+', ready '+video.readyState+')',video.seeking||video.readyState<2,lastObserved);
   cleanup();reject(error);
  };
  timer=setTimeout(deadline,STRICT_SEEK_INITIAL_MS);
  for(const n of ['seeked','loadeddata','canplay'])video.addEventListener(n,ready);
  for(const n of ['error','abort','emptied'])video.addEventListener(n,bad);
  try{next();video.currentTime=target;queueMicrotask(ready)}catch(e){cleanup();reject(e)}
 });
}
async function strictSeekVideo(video,t,timing,isCancelled=()=>false){
 const check=()=>{if(isCancelled())throw Error("Export cancelled")};check();
 if(typeof video.requestVideoFrameCallback!=='function'||typeof video.cancelVideoFrameCallback!=='function')throw Error('Strict video export requires browser frame-presentation callbacks');
 const target=seekTarget(video.duration,t),expected=expectedVideoFrame(timing,target);
 const confirmed=strictConfirmed.get(video);
 if(ptsMatches(confirmed,expected)&&!video.seeking&&video.readyState>=2)return;
 const currentExpected=()=>{try{return expectedVideoFrame(timing,video.currentTime+.0005)}catch{return null}};
 const useInitial=async()=>{
  if(!ptsMatches(strictInitial.get(video),expected)||currentExpected()?.index!==expected.index||video.seeking||video.readyState<2)return false;
  await compositorTurns();
  if(!ptsMatches(strictInitial.get(video),expected)||video.seeking||video.readyState<2)return false;
  clearInitial(video);strictConfirmed.set(video,expected.pts);return true;
 };
 if(await useInitial()){check();return;}check();
 // On a freshly loaded video, seeking inside its already displayed first
 // interval may emit no new callback. Confirm a different known PTS then
 // return, or wait for the pre-load callback on a one-frame source.
 const alternate=(observedPts)=>strictSeekRecoveryTarget(timing,video.duration,expected,currentExpected()?.index,observedPts,confirmed);
 if(confirmed===undefined&&currentExpected()?.index===expected.index){
  const alt=alternate();
  if(!alt){
   const deadline=performance.now()+2500;
   while(performance.now()<deadline){check();if(await useInitial()){check();return;}await new Promise(r=>setTimeout(r,25))}
   throw strictPresentationError('Could not confirm the original single-frame video presentation');
  }
  clearInitial(video);check();await strictSeekOnce(video,alt.target,alt.expected,isCancelled);
 }else clearInitial(video);
 try{check();await strictSeekOnce(video,target,expected,isCancelled);check()}
 catch(e){
  // A decoder still busy at its hard deadline must not be interrupted
  // with another seek on the same element. Outer strict frame recovery
  // can open one fresh original decoder before giving up.
  check();if(!e?.strictPresentationFailure||e.stalledDecoder)throw e;
  // At most one bounded re-seek from a distinct verified interval; if
  // evidence is still missing, abort rather than draw an old frame.
  const alt=alternate(e.observedPts);if(!alt)throw e;
  try{check();await strictSeekOnce(video,alt.target,alt.expected,isCancelled);check();await strictSeekOnce(video,target,expected,isCancelled);check()}
  catch(recovery){if(!recovery?.strictPresentationFailure)throw recovery;throw strictPresentationError('Could not confirm original video presentation at '+expected.pts.toFixed(6)+' seconds after bounded recovery: '+recovery.message,recovery.stalledDecoder,recovery.observedPts)}
 }
}
const presentedPts=new WeakMap();
export async function seekVideo(video,t,timing=null,isCancelled=()=>false){
 if(timing!==null){await strictSeekVideo(video,t,timing,isCancelled);return;}
 clearInitial(video);strictConfirmed.delete(video);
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

// Native source PNGs are already identity/PTS/HTTP verified by the export
// caller. Keep the HTMLImage pixel path (ImageBitmap sampling can differ),
// and explicitly own its URL until the synchronous composition draw ends.
const nativeImageLeases=new WeakMap();
export function releaseNativeOriginalImage(image){
 const lease=image&&nativeImageLeases.get(image);if(!lease)return;
 nativeImageLeases.delete(image);
 try{image.removeAttribute('src')}finally{lease.urls.revokeObjectURL(lease.url)}
}
export async function decodeNativeOriginalImage(blob,width,height,signal,{makeImage=()=>new Image(),urls=URL,deadlineMs=10000}={}){
 if(!blob||blob.type!=='image/png'||blob.size<32||blob.size>32*1024*1024||!Number.isSafeInteger(width)||!Number.isSafeInteger(height)||width<=0||height<=0||width*height>8294400)throw Error('Native original image metadata or byte bounds mismatch');
 if(signal?.aborted)throw Error('Native original frame image decode aborted');
 const image=makeImage(),url=urls.createObjectURL(blob);nativeImageLeases.set(image,{url,urls});
 let timer,stop,loaded,failed,accepted=false;
 const verify=()=>{
  if(signal?.aborted)throw Error('Native original frame image decode aborted');
  if(image.complete!==true||image.currentSrc!==url||image.src!==url)throw Error('Native original image load identity mismatch');
  if(image.naturalWidth!==width||image.naturalHeight!==height)throw Error('Native original image dimensions mismatch');
 };
 try{
  // One positive resource-load event on the same HTMLImageElement used
  // synchronously by drawSource. Do not enqueue a second decode promise
  // or accept complete/dimensions alone (a broken image can be complete).
  await new Promise((resolve,reject)=>{
   loaded=()=>{try{verify();resolve()}catch(e){reject(e)}};
   failed=()=>reject(Error('Native original frame image load failed'));
   stop=()=>reject(Error('Native original frame image decode aborted'));
   image.addEventListener('load',loaded,{once:true});image.addEventListener('error',failed,{once:true});
   signal?.addEventListener('abort',stop,{once:true});
   if(signal?.aborted){stop();return}
   timer=setTimeout(()=>reject(Error('Native original frame image load timed out')),deadlineMs);
   image.src=url;
  });
  verify();
  image.nativeOriginalVideo=true;accepted=true;return image;
 }finally{
  clearTimeout(timer);if(stop)signal?.removeEventListener('abort',stop);
  if(loaded)image.removeEventListener('load',loaded);if(failed)image.removeEventListener('error',failed);
  if(!accepted)releaseNativeOriginalImage(image);
 }
}
