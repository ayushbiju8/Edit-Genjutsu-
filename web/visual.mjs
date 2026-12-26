// Local source inspection UI. No raw frames, uploads, or semantic labels.
let request=null,notify=null,reportError=null,projectId='',key='',assets=[],reports=new Map(),busy=false,locked=false,serial=0,pendingId=null,error='',drawnId=null,drawnResult=null;
const $=id=>document.getElementById(id);
export function visualInspectionBusy(){return busy}
function put(parent,title,value){
 const pair=document.createElement('div');const dt=document.createElement('dt'),dd=document.createElement('dd');
 dt.textContent=title;dd.textContent=value;pair.append(dt,dd);parent.append(pair);
}
const pct=n=>Number.isFinite(n)?n.toFixed(1)+'%':'Unavailable';
function renderControls(){
 const panel=$('visualInspectionPanel');if(!panel)return;
 const select=$('visualAsset'),id=select.value,result=reports.get(id),status=$('visualStatus'),out=$('visualResult');
 panel.hidden=!assets.length;select.disabled=busy;
 $('visualAnalyze').disabled=busy||locked||!id;
 status.textContent=busy?'Inspecting source locally (up to 32 seconds)…':error|| (result?`${result.report.decoded_samples}/${result.report.requested_samples} decoded samples · ${result.cached?'cached':'local'}`:'Choose a source to measure its visual properties.');
 out.hidden=!result;
 // Polling updates disabled/status controls; only changed reports rebuild the DOM.
 if(drawnId===id&&drawnResult===result)return;
 drawnId=id;drawnResult=result;out.replaceChildren();
 if(!result)return;
 const r=result.report,s=r.summary;
 const dimensions=document.createElement('div');dimensions.className='visual-dimensions';
 dimensions.textContent=`${r.width}×${r.height} coded · ${r.display_aspect}:1 display · ${r.codec}`+(r.frame_rate?' · '+r.frame_rate+' fps':'');
 out.append(dimensions);
 const list=document.createElement('dl');list.className='visual-metrics';
 put(list,'Mean luma',pct(s.mean_luma_pct));put(list,'Luma spread',pct(s.mean_luma_spread_pct));
 put(list,'Saturation',pct(s.mean_saturation_pct));put(list,'Dark pixels',pct(s.dark_pixels_pct));
 put(list,'Bright pixels',pct(s.bright_pixels_pct));put(list,'Sample change',s.mean_sample_rgb_change_pct===null?'Still / one sample':pct(s.mean_sample_rgb_change_pct));
 out.append(list);
 const fit=document.createElement('p');fit.className='visual-fit';fit.textContent=`Fit suggestion: ${r.fit.mode} · cover would crop ~${r.fit.cover_crop_pct.toFixed(1)}% of source area.`;out.append(fit);
 const samples=document.createElement('div');samples.className='visual-samples';samples.setAttribute('aria-label','Requested sample times and measured colors');
 for(const sample of r.samples){
  const item=document.createElement('span'),rgb=sample.metrics.mean_rgb;
  item.className='visual-sample';item.style.backgroundColor=`rgb(${rgb.join(',')})`;
  item.title=`Requested ${sample.requested_time_seconds.toFixed(2)}s · luma ${pct(sample.metrics.mean_luma_pct)}`;
  item.setAttribute('aria-label',item.title);samples.append(item);
 }
 out.append(samples);
 if(r.decoded_samples<r.requested_samples){const warning=document.createElement('p');warning.className='visual-note';warning.textContent='Partial sample: some requested seeks failed. Metrics describe decoded samples only.';out.append(warning)}
}
export function initVisualControls(api,onChange,onError){
 request=api;notify=onChange;reportError=onError;
 const panel=document.createElement('details');panel.id='visualInspectionPanel';panel.hidden=true;
 const summary=document.createElement('summary');summary.textContent='Local visual inspection';panel.append(summary);
 const row=document.createElement('div');row.className='visual-controls';
 const select=document.createElement('select');select.id='visualAsset';select.setAttribute('aria-label','Source to inspect');select.onchange=()=>{error='';renderControls()};
 const button=document.createElement('button');button.id='visualAnalyze';button.type='button';button.textContent='Inspect source';
 row.append(select,button);panel.append(row);
 const status=document.createElement('small');status.id='visualStatus';status.setAttribute('aria-live','polite');panel.append(status);
 const out=document.createElement('div');out.id='visualResult';out.hidden=true;panel.append(out);
 const note=document.createElement('small');note.className='visual-note';note.textContent='Local decoded samples only. No semantic recognition or cloud sharing. The local planner may reuse inspected fit suggestions unless the brief specifies fit.';panel.append(note);
 $('assetGrid').before(panel);
 button.onclick=async()=>{
  if(busy||locked||!select.value)return;
  const id=select.value,epoch=serial;pendingId=id;busy=true;error='';renderControls();notify?.();
  try{
   const result=await request('/api/visual/'+encodeURIComponent(id)+'/inspect',{});
   if(epoch!==serial)return;
   reports.delete(id);while(reports.size>=32)reports.delete(reports.keys().next().value);reports.set(id,result);
  }catch(e){if(epoch===serial){error=e.message;reportError?.(e.message,true)}}
  finally{if(epoch===serial){busy=false;pendingId=null;renderControls();notify?.()}}
 };
}
export function syncVisualControls(project,id,disabled){
 if(!$('visualInspectionPanel'))return;
 locked=!!disabled;
 const next=(project?.assets||[]).filter(a=>a.kind==='image'||a.kind==='video');
 const nextKey=next.map(a=>a.id).join(',');
 if(id!==projectId||nextKey!==key){
  const switched=id!==projectId;
  projectId=id;key=nextKey;assets=next;
  if(switched){serial++;reports.clear();busy=false;pendingId=null;error=''}
  else {
   for(const a of reports.keys())if(!next.some(x=>x.id===a))reports.delete(a);
   if(pendingId&&!next.some(a=>a.id===pendingId)){serial++;busy=false;pendingId=null;error=''}
  }
  const select=$('visualAsset'),previous=select.value;select.replaceChildren();
  for(const a of assets)select.add(new Option(a.name,a.id));
  if(assets.some(a=>a.id===previous))select.value=previous;
 }else assets=next;
 renderControls();
}
